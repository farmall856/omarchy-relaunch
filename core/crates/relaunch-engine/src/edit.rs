//! The signed-world edits (D-P4). An expanding edit — `import` (add one pin,
//! or replace the pin a class already has on that workspace, with its
//! captured command) and `set-exec` (a command the user typed) —
//! becomes a proposal the panel relays to `relaunchctl commit`, reviewed and
//! authorized like a capture. A reducing edit — `drop` — becomes a request the
//! panel relays to `relaunchctl reduce`, which only ever stops launches. The
//! engine writes nothing: the signed document comes back through
//! `install-signed`.

use std::collections::BTreeMap;

use relaunch_core::{Entry, ExecSource, Proposal, Provenance};
use relaunch_desktop::canonical_exec_string;
use serde_json::{json, Value};

use crate::compositor::{self, Window};
use crate::env::Env;
use crate::index::{DesktopIndex, Launcher};
use crate::launcher;
use crate::propose::{
    commit_reply, fresh_id, observe, pin, read_base, require_current, root_of, standings, Base,
    Observed, PinAt, Standing, Unsupported,
};
use crate::resolve::{capture_label, capture_resolve, display_label};

/// The base's entries with `entry` put in its id's place, in canonical order.
fn with_entry(base: &Base, entry: Entry) -> Proposal {
    let mut by_id: BTreeMap<String, Entry> = base
        .entries
        .iter()
        .map(|e| (e.class.clone(), e.clone()))
        .collect();
    by_id.insert(entry.class.clone(), entry);
    Proposal {
        pre_launch_ms: base.pre_launch_ms,
        post_launch_ms: base.post_launch_ms,
        entries: by_id.into_values().collect(),
    }
}

/// The shell a typed command runs under, by absolute path, so nothing earlier
/// on `PATH` can stand in for it.
const SHELL: &str = "/usr/bin/bash";

/// The window `import` pins.
#[derive(Clone, Copy, Debug)]
pub enum Target<'a> {
    /// The open window at this compositor address, on its own workspace.
    Address(&'a str),
    /// A window class, pinned to this workspace: its window there if one is
    /// open (one without a pin first), else its first window elsewhere, else
    /// none (only a root-owned system launcher can then name a command).
    Class(&'a str, u32),
}

/// `import --address A` or `import --class C --workspace N`: pin one window,
/// enabled, with the command its capture yields (spec §8/§9). Where it stands
/// is decided by [`standings`], the matcher `list` and `propose` use: a window
/// that is already a pin's replaces that pin, keeping what a Save keeps (its
/// id, an `overrides-table` command, a label); any other window is a new pin.
///
/// # Errors
///
/// A message if the base is unreadable, the window is not open or nothing
/// can be pinned for it, or the result would not validate.
pub fn import(env: &Env, target: Target<'_>) -> Result<Value, String> {
    let base = read_base(&env.config_dir)?;
    require_current(env, &base)?;
    let windows = compositor::clients(env).unwrap_or_default();
    let index = DesktopIndex::build(&env.app_dirs, Launcher::detect(&env.path));
    let mut observed = observe(&env.proc, &index, &windows);
    let pins: Vec<PinAt<'_>> = base.entries.iter().map(PinAt::from).collect();
    let (pick, named) = match target {
        Target::Address(address) => (
            windows
                .iter()
                .position(|w| w.address == address)
                .ok_or_else(|| format!("import: no open window at {address}"))?,
            address,
        ),
        Target::Class(class, workspace) => (
            pick_of_class(env, &index, &pins, &mut observed, class, workspace)?,
            class,
        ),
    };
    let stand = standings(
        &pins,
        &observed.iter().map(Option::as_ref).collect::<Vec<_>>(),
    );
    let root = root_of(&stand, pick);
    let stored = match stand.get(root) {
        Some(&Standing::Pinned(k)) => base.entries.get(k),
        Some(Standing::Unsupported(why)) => return Err(refusal(*why, named)),
        _ => None,
    };
    let Some(Some(observed)) = observed.get(root) else {
        return Err(refusal(Unsupported::NoProcess, named));
    };
    let (Some(source), Ok(workspace)) = (
        observed.capture.source,
        u32::try_from(observed.window.workspace),
    ) else {
        return Err(refusal(Unsupported::NoCommand, named));
    };
    let place = (observed.capture.class.clone(), workspace);
    let mut taken = base.entries.iter().map(|e| e.class.clone()).collect();
    let new_id = || fresh_id(&mut taken, &place);
    let entry = Entry {
        enabled: true,
        ..pin(&env.config_dir, stored, new_id, observed, source, workspace)?
    };
    entry.validate().map_err(|e| format!("import: {e:?}"))?;
    Ok(Value::Object(commit_reply(
        &base,
        &with_entry(&base, entry),
    )?))
}

/// Why `import` pins nothing for `named`.
fn refusal(why: Unsupported, named: &str) -> String {
    match why {
        Unsupported::NoCommand => format!(
            "import: no verifiable launch command for {named}: an untrusted (XWayland) window is trusted only through a root-owned launcher. Install a .desktop for it in /usr/share/applications (one under ~/.local/share is not trusted for such a window)."
        ),
        Unsupported::NoProcess => {
            format!("import: the compositor reports no process for the window {named}")
        }
        Unsupported::SpecialWorkspace => format!(
            "import: {named} is on a special workspace; a pin names workspace 1 or higher"
        ),
    }
}

/// The window [`Target::Class`] pins, as an index into `observed`, moved to
/// `workspace`: its window there (one without a pin first), else its first
/// window elsewhere, else one added for the class with no window open.
fn pick_of_class(
    env: &Env,
    index: &DesktopIndex,
    pins: &[PinAt<'_>],
    observed: &mut Vec<Option<Observed>>,
    class: &str,
    workspace: u32,
) -> Result<usize, String> {
    if workspace < 1 {
        return Err("import requires --workspace N (N>=1)".into());
    }
    let ws = i64::from(workspace);
    let stand = standings(
        pins,
        &observed.iter().map(Option::as_ref).collect::<Vec<_>>(),
    );
    let of_class: Vec<(usize, i64)> = observed
        .iter()
        .enumerate()
        .filter_map(|(i, o)| {
            o.as_ref()
                .filter(|o| o.window.class.eq_ignore_ascii_case(class))
                .map(|o| (i, o.window.workspace))
        })
        .collect();
    let here = || of_class.iter().filter(|&&(_, w)| w == ws).map(|&(i, _)| i);
    let pick = here()
        .find(|&i| stand.get(root_of(&stand, i)) == Some(&Standing::New))
        .or_else(|| here().next())
        .or_else(|| of_class.first().map(|&(i, _)| i));
    let pick = if let Some(i) = pick {
        i
    } else {
        let capture = capture_resolve(&env.proc, index, class, 0, Some(true), false);
        let label = capture_label(index, &capture);
        observed.push(Some(Observed {
            window: Window {
                address: String::new(),
                pid: None,
                class: capture.class.clone(),
                workspace: ws,
                floating: None,
                xwayland: None,
                monitor: None,
                title: String::new(),
            },
            capture,
            label,
        }));
        observed.len() - 1
    };
    if let Some(Some(o)) = observed.get_mut(pick) {
        o.window.workspace = ws;
    }
    Ok(pick)
}

/// `set-exec --class ID --exec-stdin`: give a stored pin a command the user
/// typed (`overrides-table`) — run directly when it is plain words
/// ([`crate::execcheck::plain_argv`]), else as `bash -c <command>` —
/// shown in the reviewed diff and never validated beyond the signed
/// document's structural rules. [`exec_text`] is its inverse.
///
/// # Errors
///
/// A message if the class has no stored entry, the command is empty, or the
/// result would not validate.
pub fn set_exec(env: &Env, class: &str, exec: &str) -> Result<Value, String> {
    if exec.is_empty() {
        return Err("set-exec requires a command on stdin (--exec-stdin)".into());
    }
    let base = read_base(&env.config_dir)?;
    require_current(env, &base)?;
    let stored = base
        .entries
        .iter()
        .find(|e| e.class == class)
        .ok_or_else(|| format!("no relaunch entry for class: {class}"))?;
    let index = DesktopIndex::build(&env.app_dirs, Launcher::detect(&env.path));
    let label = if stored.label.is_empty() {
        display_label(&index, &stored.window_class, exec)
    } else {
        stored.label.clone()
    };
    let argv = crate::execcheck::plain_argv(exec)
        .unwrap_or_else(|| vec![SHELL.to_owned(), "-c".to_owned(), exec.to_owned()]);
    let exec = canonical_exec_string(&argv);
    let entry = Entry {
        launcher: launcher::binding(&env.config_dir, &stored.class, &label, &exec, None)?,
        cwd: None,
        exec,
        exec_source: ExecSource::OverridesTable,
        provenance: Provenance::None,
        label,
        ..stored.clone()
    };
    entry.validate().map_err(|e| format!("set-exec: {e:?}"))?;
    Ok(Value::Object(commit_reply(
        &base,
        &with_entry(&base, entry),
    )?))
}

/// `set-delays --pre MS --post MS`: the signed waits before and after each
/// launch within a same-app group. The pins are kept as they are; the change
/// is reviewed and authorized like any other.
///
/// # Errors
///
/// A message if the base is unreadable or a delay is above the signed bound.
pub fn set_delays(env: &Env, pre: u32, post: u32) -> Result<Value, String> {
    if pre > relaunch_core::MAX_DELAY_MS || post > relaunch_core::MAX_DELAY_MS {
        return Err(format!(
            "set-delays: a delay is at most {} ms",
            relaunch_core::MAX_DELAY_MS
        ));
    }
    let base = read_base(&env.config_dir)?;
    require_current(env, &base)?;
    let proposal = Proposal {
        pre_launch_ms: pre,
        post_launch_ms: post,
        entries: base.entries.clone(),
    };
    Ok(Value::Object(commit_reply(&base, &proposal)?))
}

/// A signed `exec` as the command line `set-exec` reads back to it: a typed
/// `bash -c TEXT` is TEXT, any other argv its words, quoted.
#[must_use]
pub fn exec_text(exec: &str) -> String {
    match relaunch_desktop::split_canonical_exec(exec).as_slice() {
        [shell, flag, text] if shell == SHELL && flag == "-c" => text.clone(),
        argv => crate::shell::quote_command(argv),
    }
}

/// `drop --class C`: the panel's reply for a reducing change (`relaunchctl
/// reduce`): `{ok, kind: "reduce", base, reduceJson}`.
///
/// # Errors
///
/// A message if there is no signed entry for the class.
pub fn drop(env: &Env, class: &str) -> Result<Value, String> {
    let base = read_base(&env.config_dir)?;
    require_current(env, &base)?;
    if !base.entries.iter().any(|e| e.class == class) {
        return Err(format!("no relaunch entry for class: {class}"));
    }
    let request = json!({ "base": base.text, "ops": [{ "op": "drop", "class": class }] });
    Ok(
        json!({ "ok": true, "kind": "reduce", "base": base.text, "reduceJson": request.to_string() }),
    )
}
