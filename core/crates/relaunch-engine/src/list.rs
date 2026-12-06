//! `list`: the panel's view of Relaunch — the stored entries, the open
//! windows not in Relaunch, the startup inventory, and the boot state.
//! Every open window is accounted for once: as a stored pin's window or as a
//! `running` row, by the matcher `propose` uses ([`standings`]).
//! Read only: listing never writes a file (D-P4; the hooks are `ensure-hooks`).

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::path::Path;

use relaunch_sys::paths::{
    CONFIG_FILE, DISABLED_FLAG, LAST_BOOT_JSON, LAST_BOOT_LOG, SKIP_ONCE_FLAG,
};
use serde_json::{json, Map, Number, Value};

use relaunch_core::MAX_ENTRIES;

use crate::compositor::{self, Window};
use crate::env::Env;
use crate::execcheck::{exec_is_ok_in, Mode};
use crate::index::{DesktopIndex, Launcher};
use crate::jq::at;
use crate::propose::{observe, root_of, standings, Observed, PinAt, Standing};
use crate::resolve::override_exec;
use crate::shell::Exec;
use crate::startup::{self, StartupItem};
use crate::stored::{self, Stored, StoredEntry};

/// The generated rules file (shown as `snippetPath`).
const RULES_FILE: &str = "rules.lua";
const OVERRIDES_FILE: &str = "overrides.json";

/// `{disabled, skipOnce, active}` from the flag files (and a legacy file's
/// `skipOnce`).
#[must_use]
pub fn boot_state(config_dir: &Path, stored: &Stored) -> Value {
    let disabled = config_dir.join(DISABLED_FLAG).exists();
    let skip = config_dir.join(SKIP_ONCE_FLAG).exists() || stored.skip_once;
    json!({ "disabled": disabled, "skipOnce": skip, "active": !(disabled || skip) })
}

/// `last-boot.json` plus the log text (`text`, trailing newlines removed) and
/// `logPath`; `null` without a readable record.
#[must_use]
pub fn last_boot_state(config_dir: &Path) -> Value {
    let read = |name: &str| {
        relaunch_sys::fs::read_regular_capped(
            &config_dir.join(name),
            relaunch_sys::fs::MAX_FILE_BYTES,
        )
    };
    let Ok(Value::Object(mut record)) = read(LAST_BOOT_JSON)
        .map_err(|_| ())
        .and_then(|b| serde_json::from_slice::<Value>(&b).map_err(|_| ()))
    else {
        return Value::Null;
    };
    let text = read(LAST_BOOT_LOG)
        .map(|b| {
            String::from_utf8_lossy(&b)
                .trim_end_matches('\n')
                .to_owned()
        })
        .unwrap_or_default();
    record.insert("text".into(), json!(text));
    record.insert(
        "logPath".into(),
        json!(config_dir.join(LAST_BOOT_LOG).to_string_lossy()),
    );
    Value::Object(record)
}

/// The overrides table must be a JSON object when present (it is never
/// created here).
fn require_overrides_parseable(config_dir: &Path) -> Result<(), String> {
    let path = config_dir.join(OVERRIDES_FILE);
    if !path.exists() {
        return Ok(());
    }
    relaunch_sys::fs::read_regular_capped(&path, relaunch_sys::fs::MAX_FILE_BYTES)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(Value::is_object)
        .map(|_| ())
        .ok_or_else(|| format!("parse overrides: {}", path.display()))
}

/// jq's order for the numbers a workspace holds.
fn num_cmp(a: &Number, b: &Number) -> Ordering {
    a.as_f64()
        .unwrap_or(0.0)
        .total_cmp(&b.as_f64().unwrap_or(0.0))
}

/// The stored command, or the class guess for an entry with none.
fn exec_or_guess(class: &str, exec: &str) -> String {
    if exec.is_empty() {
        Exec::guess(class).into_string()
    } else {
        exec.to_owned()
    }
}

/// What `list` shows of each open window, decided by the one matcher
/// ([`standings`]): the address of every window a stored pin covers, per pin
/// index, and one `running` row for every other window. Each window is in
/// exactly one of the two.
fn windows_rows(
    stored: &Stored,
    observed: &[Option<Observed>],
    windows: &[Window],
) -> (Vec<Vec<String>>, Vec<Map<String, Value>>) {
    let pins: Vec<PinAt<'_>> = stored
        .entries
        .iter()
        .map(|e| PinAt {
            window_class: &e.window_class,
            workspace: e
                .workspace
                .as_u64()
                .and_then(|w| u32::try_from(w).ok())
                .unwrap_or(0),
            exec: &e.exec,
        })
        .collect();
    let stand = standings(
        &pins,
        &observed.iter().map(Option::as_ref).collect::<Vec<_>>(),
    );
    let full = stored.entries.len() >= MAX_ENTRIES;
    let mut covered: Vec<Vec<String>> = vec![Vec::new(); stored.entries.len()];
    let mut running: Vec<(i64, usize, Map<String, Value>)> = Vec::new();
    for (i, w) in windows.iter().enumerate() {
        let root = root_of(&stand, i);
        let (state, reason) = match stand.get(root) {
            Some(&Standing::Pinned(k)) => {
                if let Some(open) = covered.get_mut(k) {
                    open.push(w.address.clone());
                }
                continue;
            }
            Some(Standing::Unsupported(why)) => ("unsupported", Some(why.code())),
            _ if full => ("unsupported", Some("entry-limit")),
            _ => ("addable", None),
        };
        let o = observed.get(i).and_then(Option::as_ref);
        let class = o.map_or(w.class.as_str(), |o| o.capture.class.as_str());
        let label = o
            .map(|o| o.label.as_str())
            .filter(|l| !l.is_empty())
            .unwrap_or(class);
        let source = o
            .and_then(|o| o.capture.source)
            .map_or(json!("unverified"), |s| json!(s));
        let same_as = windows
            .get(root)
            .filter(|_| root != i)
            .map(|t| t.address.as_str());
        let mut row = Map::new();
        for (k, v) in [
            ("id", json!(format!("running:{}", w.address))),
            ("kind", json!("running")),
            ("address", json!(w.address)),
            ("class", json!(class)),
            ("windowClass", json!(w.class)),
            ("label", json!(label)),
            ("exec", json!(o.map_or("", |o| o.capture.exec.as_str()))),
            ("execSource", source),
            ("workspace", json!(w.workspace)),
            ("state", json!(state)),
            ("reason", json!(reason)),
            ("sameAs", json!(same_as)),
            ("enabled", json!(false)),
            ("inRelaunch", json!(false)),
        ] {
            row.insert(k.into(), v);
        }
        running.push((w.workspace, i, row));
    }
    running.sort_by_key(|&(ws, i, _)| (ws, i));
    (covered, running.into_iter().map(|(_, _, r)| r).collect())
}

fn rows(
    stored: &Stored,
    startup: &[StartupItem],
    observed: &[Option<Observed>],
    windows: &[Window],
) -> Vec<Map<String, Value>> {
    let obj = |v: Value| match v {
        Value::Object(m) => m,
        _ => Map::new(),
    };
    let (covered, from_running) = windows_rows(stored, observed, windows);

    let mut entries: Vec<(&StoredEntry, &Vec<String>)> =
        stored.entries.iter().zip(&covered).collect();
    entries.sort_by(|(a, _), (b, _)| {
        num_cmp(&a.workspace, &b.workspace)
            .then_with(|| a.window_class.cmp(&b.window_class))
            .then_with(|| a.class.cmp(&b.class))
    });
    let from_relaunch = entries.into_iter().map(|(e, open)| {
        obj(json!({
            "id": format!("relaunch:{}", e.class), "kind": "relaunch", "class": e.class,
            "windowClass": e.window_class,
            "label": if e.label.is_empty() { &e.window_class } else { &e.label },
            "exec": exec_or_guess(&e.window_class, &e.exec), "execSource": e.exec_source,
            "execText": relaunch_shell::display::command_text(&e.exec).text,
            "execEditable": relaunch_shell::display::command_text(&e.exec).editable,
            "cwdText": relaunch_shell::display::folder_text(e.cwd.as_deref()),
            "workspace": e.workspace, "enabled": e.enabled, "inRelaunch": true,
            "windows": open,
        }))
    });

    let from_startup = startup.iter().map(|s| {
        obj(json!({
            "id": s.id, "kind": "startup", "class": s.class,
            "label": if s.class.is_empty() { &s.exec } else { &s.class },
            "exec": s.exec, "workspace": 0, "enabled": false, "inRelaunch": false,
        }))
    });

    from_running
        .into_iter()
        .chain(from_relaunch)
        .chain(from_startup)
        .collect()
}

/// How boot runs an entry's command: a signed entry's, or a legacy desktop
/// launcher's, as argv; anything else through the shell.
fn run_mode(signed: bool, source: &str) -> Mode {
    if signed || source == "desktop-file" {
        Mode::Direct
    } else {
        Mode::Shell
    }
}

/// Add `execSource` (filled in when unknown), `execOk` and `unverified`.
/// `signed` says the item's `exec` is a signed entry's argv.
fn decorate(env: &Env, mut item: Map<String, Value>, signed: bool) -> Value {
    let field = |k: &str| {
        item.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (class, exec, mut source) = (field("class"), field("exec"), field("execSource"));
    let (ok, unverified) = if class.is_empty() {
        (true, false)
    } else {
        if source.is_empty() {
            if override_exec(&env.config_dir, &class).is_some() {
                "overrides-table".clone_into(&mut source);
            } else if exec == class.to_lowercase() || exec == Exec::guess(&class).as_str() {
                "guess".clone_into(&mut source);
            }
        }
        (
            exec_is_ok_in(&exec, &env.path, run_mode(signed, &source)),
            source == "guess" || source == "cmdline",
        )
    };
    item.insert("execSource".into(), json!(source));
    item.insert("execOk".into(), json!(ok));
    item.insert("unverified".into(), json!(unverified));
    Value::Object(item)
}

/// The full panel state (`list --json`).
///
/// # Errors
///
/// A message if the configuration or the overrides table is malformed, or the
/// window list cannot be read.
pub fn state(env: &Env) -> Result<Value, String> {
    require_overrides_parseable(&env.config_dir)?;
    let stored = stored::read(&env.config_dir)?;
    let startup = env
        .autostart
        .as_deref()
        .map(startup::scan)
        .unwrap_or_default();
    let windows = compositor::clients(env)?;
    let entries: Vec<Value> = stored
        .entries
        .iter()
        .map(|e| match serde_json::to_value(e) {
            Ok(Value::Object(m)) => decorate(env, m, stored.signed),
            _ => Value::Null,
        })
        .collect();
    let index = DesktopIndex::build(&env.app_dirs, Launcher::detect(&env.path));
    let observed = observe(&env.proc, &index, &windows);
    let rows: Vec<Value> = rows(&stored, &startup, &observed, &windows)
        .into_iter()
        .map(|r| {
            let signed = stored.signed && r.get("kind") == Some(&json!("relaunch"));
            decorate(env, r, signed)
        })
        .collect();
    let warnings: Vec<Value> = entries
        .iter()
        .filter(|e| at(e, "execOk") == false)
        .map(|e| {
            let exec = at(e, "exec").as_str().unwrap_or_default();
            let first = exec
                .split(' ')
                .next()
                .filter(|_| !exec.is_empty())
                .unwrap_or(exec);
            json!({
                "class": at(e, "class"), "exec": at(e, "exec"), "execSource": at(e, "execSource"),
                "execOk": at(e, "execOk"), "message": format!("command not found: {first}"),
            })
        })
        .collect();
    Ok(json!({
        "ok": true,
        "preLaunchMs": stored.pre_launch_ms,
        "postLaunchMs": stored.post_launch_ms,
        "entries": entries,
        "startup": startup,
        "rows": rows,
        "boot": boot_state(&env.config_dir, &stored),
        "outOfDate": crate::propose::read_base(&env.config_dir)
            .is_ok_and(|b| crate::propose::out_of_date(env, &b)),
        "lastBoot": last_boot_state(&env.config_dir),
        "snippetPath": env.config_dir.join(RULES_FILE).to_string_lossy(),
        "configPath": env.config_dir.join(CONFIG_FILE).to_string_lossy(),
        "warnings": warnings,
    }))
}

/// `%-Ns`, padded by characters.
fn pad(s: &str, width: usize) -> String {
    let n = s.chars().count();
    format!("{s}{}", " ".repeat(width.saturating_sub(n)))
}

/// The text listing (`list` without `--json`).
///
/// # Errors
///
/// As [`state`], for the configuration and overrides.
pub fn text(env: &Env) -> Result<String, String> {
    require_overrides_parseable(&env.config_dir)?;
    let stored = stored::read(&env.config_dir)?;
    let boot = boot_state(&env.config_dir, &stored);
    let mut out = String::new();
    let mode = if at(&boot, "disabled") == true {
        "disabled"
    } else if at(&boot, "skipOnce") == true {
        "skip-next"
    } else {
        "on"
    };
    let _ = writeln!(out, "boot: {mode}");
    if stored.entries.is_empty() {
        out.push_str("No relaunch entries. Capture them from the panel.\n");
    } else {
        let _ = writeln!(
            out,
            "{} {} {} {} exec",
            pad("ws", 4),
            pad("on", 3),
            pad("name", 22),
            pad("class", 22)
        );
        for e in &stored.entries {
            let label = if e.label.is_empty() {
                &e.window_class
            } else {
                &e.label
            };
            let exec = if e.exec.is_empty() {
                format!("{} *", Exec::guess(&e.window_class).as_str())
            } else {
                e.exec.clone()
            };
            let on = if e.enabled { "x" } else { " " };
            let _ = writeln!(
                out,
                "{} [{on}] {} {} {exec}",
                pad(&e.workspace.to_string(), 4),
                pad(label, 22),
                pad(&e.window_class, 22)
            );
        }
    }
    let startup = env
        .autostart
        .as_deref()
        .map(startup::scan)
        .unwrap_or_default();
    if !startup.is_empty() {
        out.push_str("\nstartup apps (autostart.lua):\n");
        for s in &startup {
            let _ = writeln!(out, "  [{}] {}  class={}", s.kind, s.exec, s.class);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launcher_is_judged_as_argv_and_a_shell_command_as_shell() {
        let dir = std::env::temp_dir().join(format!("relaunch-list-mode-{}", std::process::id()));
        let env = Env::from_vars(
            |name| match name {
                "RELAUNCH_CONFIG_DIR" => Some(dir.clone().into_os_string()),
                "PATH" => Some("/usr/bin:/bin".into()),
                _ => None,
            },
            &crate::env::sandbox_dirs(&dir),
        );
        let ok = |source: &str, signed: bool| {
            let mut m = Map::new();
            m.insert("class".into(), json!("c"));
            m.insert("exec".into(), json!("cd /"));
            m.insert("execSource".into(), json!(source));
            at(&decorate(&env, m, signed), "execOk").clone()
        };
        assert_eq!(
            ok("desktop-file", false),
            json!(false),
            "execve cannot run a builtin"
        );
        assert_eq!(
            ok("overrides-table", false),
            json!(true),
            "a legacy shell command"
        );
        assert_eq!(
            ok("overrides-table", true),
            json!(false),
            "every signed entry is run as argv"
        );
    }

    use std::collections::BTreeSet;
    use std::path::Path;

    use relaunch_core::{Entry, ExecSource, Provenance};

    use crate::propose::{build, Base};
    use crate::resolve::Capture;

    fn window(address: &str, class: &str, workspace: i64) -> Window {
        Window {
            address: address.to_owned(),
            pid: Some(1),
            class: class.to_owned(),
            workspace,
            floating: None,
            xwayland: Some(false),
            monitor: None,
            title: String::new(),
        }
    }

    fn runs(class: &str, argv: &[&str]) -> Capture {
        let argv: Vec<String> = argv.iter().map(|&a| a.to_owned()).collect();
        Capture {
            class: class.to_owned(),
            exec: relaunch_desktop::canonical_exec_string(&argv),
            argv,
            source: Some(ExecSource::Cmdline),
            provenance: Provenance::Host,
            desktop: None,
            cwd: None,
            hosted: None,
            trusted_window: true,
        }
    }

    fn seen(w: &Window, capture: Capture, label: &str) -> Observed {
        Observed {
            window: w.clone(),
            capture,
            label: label.to_owned(),
        }
    }

    /// One window of every kind `list` can meet, with its capture, and the
    /// signed pins some of them are the windows of.
    fn every_case() -> (Vec<(Window, Option<Observed>)>, Vec<Entry>) {
        let mut cases = Vec::new();
        let mut add =
            |address: &str, class: &str, ws: i64, capture: Option<Capture>, label: &str| {
                let w = window(address, class, ws);
                let o = capture.map(|c| seen(&w, c, label));
                cases.push((w, o));
            };
        // Pinned, alone at its place.
        add(
            "0xa",
            "signal",
            5,
            Some(runs("signal", &["signal-desktop"])),
            "Signal",
        );
        // The 2026-11-15 report: btop in a foot on 9, foot pins on 6 and 7.
        add(
            "0xb",
            "foot",
            6,
            Some(runs("foot", &["foot", "-e", "bash"])),
            "bash",
        );
        add(
            "0xc",
            "foot",
            9,
            Some(runs("foot", &["foot", "-e", "btop"])),
            "btop",
        );
        // Two windows of one class at a pinned place, different commands.
        add("0xd", "foot", 7, Some(runs("foot", &["foot"])), "Foot");
        add(
            "0xe",
            "foot",
            7,
            Some(runs("foot", &["foot", "-e", "htop"])),
            "htop",
        );
        // An identical second window of a pinned one, and of an unpinned one.
        add(
            "0xf",
            "signal",
            5,
            Some(runs("signal", &["signal-desktop"])),
            "Signal",
        );
        add(
            "0x10",
            "disktree",
            7,
            Some(runs("disktree", &["disktree"])),
            "disktree",
        );
        add(
            "0x11",
            "disktree",
            7,
            Some(runs("disktree", &["disktree"])),
            "disktree",
        );
        // Nothing can be pinned: special workspace, no command, no process.
        add(
            "0x12",
            "scratch",
            -98,
            Some(runs("scratch", &["scratch"])),
            "scratch",
        );
        add(
            "0x13",
            "legacy-x11",
            3,
            Some(Capture {
                source: None,
                trusted_window: false,
                ..runs("legacy-x11", &["x"])
            }),
            "legacy-x11",
        );
        add("0x14", "", 2, None, "");
        // A second instance of a pinned app on another workspace.
        add(
            "0x15",
            "signal",
            8,
            Some(runs("signal", &["signal-desktop"])),
            "Signal",
        );

        let pinned = ["0xa", "0xb", "0xd"];
        let first: Vec<Observed> = cases
            .iter()
            .filter(|(w, _)| pinned.contains(&w.address.as_str()))
            .filter_map(|(_, o)| o.clone())
            .collect();
        let mut entries = build(Path::new("/nonexistent"), &Base::default(), first)
            .unwrap()
            .proposal
            .entries;
        // A pin with no window open, on the workspace of nothing.
        let mut gone = entries[0].clone();
        "relauncher-00000000000000ff".clone_into(&mut gone.class);
        "gone".clone_into(&mut gone.window_class);
        entries.push(gone);
        (cases, entries)
    }

    fn stored_of(entries: &[Entry]) -> Stored {
        Stored {
            signed: true,
            entries: entries
                .iter()
                .map(|e| StoredEntry {
                    class: e.class.clone(),
                    window_class: e.window_class.clone(),
                    workspace: Number::from(e.workspace),
                    exec: e.exec.clone(),
                    exec_source: String::new(),
                    enabled: e.enabled,
                    label: e.label.clone(),
                    float: e.float,
                    cwd: e.cwd.clone(),
                })
                .collect(),
            ..Stored::empty()
        }
    }

    /// Every window is exactly once either a pin's window or a not-in-relaunch
    /// row with a state, and a row is never a pinned window.
    fn assert_partition(stored: &Stored, cases: &[(Window, Option<Observed>)]) {
        let windows: Vec<Window> = cases.iter().map(|(w, _)| w.clone()).collect();
        let observed: Vec<Option<Observed>> = cases.iter().map(|(_, o)| o.clone()).collect();
        let (covered, running) = windows_rows(stored, &observed, &windows);
        let mut seen: Vec<String> = covered.iter().flatten().cloned().collect();
        for r in &running {
            let state = r.get("state").and_then(Value::as_str).unwrap_or_default();
            let reason = r.get("reason").and_then(Value::as_str);
            assert!(
                (state == "addable" && reason.is_none())
                    || (state == "unsupported" && reason.is_some()),
                "{r:?}"
            );
            seen.push(
                r.get("address")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            );
        }
        let mut all: Vec<String> = windows.iter().map(|w| w.address.clone()).collect();
        seen.sort();
        all.sort();
        assert_eq!(seen, all, "each window exactly once");
    }

    #[test]
    fn every_open_window_is_a_pins_or_a_row_exactly_once() {
        let (cases, entries) = every_case();
        let stored = stored_of(&entries);
        assert_partition(&stored, &cases);
        let windows: Vec<Window> = cases.iter().map(|(w, _)| w.clone()).collect();
        let observed: Vec<Option<Observed>> = cases.iter().map(|(_, o)| o.clone()).collect();
        let (covered, running) = windows_rows(&stored, &observed, &windows);
        let row = |a: &str| {
            running
                .iter()
                .find(|r| r.get("address") == Some(&json!(a)))
                .map(|r| {
                    (
                        r.get("state")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                        r.get("reason").and_then(Value::as_str).map(str::to_owned),
                        r.get("label")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned(),
                    )
                })
        };
        let addable = |label: &str| Some(("addable".to_owned(), None, label.to_owned()));
        let unsupported = |why: &str, label: &str| {
            Some((
                "unsupported".to_owned(),
                Some(why.to_owned()),
                label.to_owned(),
            ))
        };
        assert_eq!(
            row("0xc"),
            addable("btop"),
            "pins of its class elsewhere do not hide it"
        );
        assert_eq!(row("0xe"), addable("htop"));
        assert_eq!(row("0x10"), addable("disktree"));
        assert_eq!(row("0x11"), addable("disktree"));
        assert_eq!(
            running
                .iter()
                .find(|r| r.get("address") == Some(&json!("0x11")))
                .and_then(|r| r.get("sameAs")),
            Some(&json!("0x10"))
        );
        assert_eq!(row("0x12"), unsupported("special-workspace", "scratch"));
        assert_eq!(row("0x13"), unsupported("no-command", "legacy-x11"));
        assert_eq!(row("0x14"), unsupported("no-process", ""));
        assert_eq!(
            row("0x15"),
            addable("Signal"),
            "a second instance elsewhere"
        );
        for pinned in ["0xa", "0xb", "0xd", "0xf"] {
            assert_eq!(row(pinned), None, "{pinned} is a pin's window");
        }
        let signal = entries
            .iter()
            .position(|e| e.window_class == "signal")
            .unwrap();
        assert_eq!(covered[signal], ["0xa", "0xf"]);
        assert!(covered.last().unwrap().is_empty(), "a pin with no window");
    }

    #[test]
    fn a_full_list_offers_no_window_to_add() {
        let (cases, mut entries) = every_case();
        let pad = entries[0].clone();
        while entries.len() < MAX_ENTRIES {
            let mut e = pad.clone();
            e.window_class = format!("pad-{}", entries.len());
            entries.push(e);
        }
        let windows: Vec<Window> = cases.iter().map(|(w, _)| w.clone()).collect();
        let observed: Vec<Option<Observed>> = cases.iter().map(|(_, o)| o.clone()).collect();
        let (_, running) = windows_rows(&stored_of(&entries), &observed, &windows);
        let reason = |a: &str| {
            running
                .iter()
                .find(|r| r.get("address") == Some(&json!(a)))
                .and_then(|r| r.get("reason"))
                .cloned()
        };
        assert_eq!(reason("0xc"), Some(json!("entry-limit")));
        assert_eq!(reason("0x12"), Some(json!("special-workspace")));
    }

    #[test]
    fn no_subset_or_order_of_windows_loses_one() {
        let (cases, entries) = every_case();
        let stored = stored_of(&entries);
        let n = cases.len();
        for mask in 0u32..(1 << n) {
            let subset: Vec<_> = (0..n)
                .filter(|i| mask & (1 << i) != 0)
                .map(|i| cases[i].clone())
                .collect();
            assert_partition(&stored, &subset);
            let mut reversed = subset.clone();
            reversed.reverse();
            assert_partition(&stored, &reversed);
            if !subset.is_empty() {
                let mut rotated = subset.clone();
                rotated.rotate_left(mask as usize % subset.len());
                assert_partition(&stored, &rotated);
            }
        }
    }

    #[test]
    fn every_order_of_the_shared_places_loses_no_window() {
        let (cases, entries) = every_case();
        let stored = stored_of(&entries);
        let core: Vec<_> = cases
            .iter()
            .filter(|(w, _)| {
                ["0xa", "0xd", "0xe", "0xf", "0x10", "0x11"].contains(&w.address.as_str())
            })
            .cloned()
            .collect();
        let mut order: Vec<usize> = (0..core.len()).collect();
        let mut count = 0;
        // Heap's algorithm: every permutation once.
        let mut c = vec![0usize; order.len()];
        let check = |order: &[usize]| {
            let permuted: Vec<_> = order.iter().map(|&i| core[i].clone()).collect();
            assert_partition(&stored, &permuted);
        };
        check(&order);
        count += 1;
        let mut i = 0;
        while i < order.len() {
            if c[i] < i {
                if i % 2 == 0 {
                    order.swap(0, i);
                } else {
                    order.swap(c[i], i);
                }
                check(&order);
                count += 1;
                c[i] += 1;
                i = 0;
            } else {
                c[i] = 0;
                i += 1;
            }
        }
        assert_eq!(count, 720);
    }

    #[test]
    fn list_and_save_match_each_window_to_the_same_pin() {
        let (cases, entries) = every_case();
        let stored = stored_of(&entries);
        let windows: Vec<Window> = cases.iter().map(|(w, _)| w.clone()).collect();
        let observed: Vec<Option<Observed>> = cases.iter().map(|(_, o)| o.clone()).collect();
        let (covered, running) = windows_rows(&stored, &observed, &windows);
        let base = Base {
            entries: entries.clone(),
            ..Base::default()
        };
        let save = build(
            Path::new("/nonexistent"),
            &base,
            observed.iter().flatten().cloned().collect(),
        )
        .unwrap();
        let ids: BTreeSet<&str> = entries.iter().map(|e| e.class.as_str()).collect();
        let kept: BTreeSet<&str> = save
            .proposal
            .entries
            .iter()
            .map(|e| e.class.as_str())
            .filter(|c| ids.contains(c))
            .collect();
        let listed: BTreeSet<&str> = entries
            .iter()
            .zip(&covered)
            .filter(|(_, open)| !open.is_empty())
            .map(|(e, _)| e.class.as_str())
            .collect();
        assert_eq!(
            kept, listed,
            "the pins a Save keeps are the pins list shows open"
        );
        let new_pins = save.proposal.entries.len() - kept.len();
        let addable_roots = running
            .iter()
            .filter(|r| r.get("state") == Some(&json!("addable")))
            .filter(|r| r.get("sameAs") == Some(&Value::Null))
            .count();
        assert_eq!(
            new_pins, addable_roots,
            "a Save adds exactly the addable windows"
        );
    }

    #[test]
    fn columns_are_padded_by_characters() {
        assert_eq!(pad("Café", 6), "Café  ");
        assert_eq!(pad("ab", 4), "ab  ");
        assert_eq!(pad("toolongvalue", 4), "toolongvalue");
    }
}
