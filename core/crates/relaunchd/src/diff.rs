//! The service-computed review of a change: a plain-language summary (what
//! will open at login), the escaped diff behind it, the short credential-prompt
//! text, and the D7 caps that keep a change reviewable.
//!
//! The service is filesystem-blind, so the caps are byte/count limits it can
//! know (spec §D7): never QML geometry. The panel shows the summary and diff
//! bytes verbatim (spec §3.1); the service never truncates — it refuses instead.

use relaunch_core::{Entry, SignedConfig};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Max changed entries per transaction (spec §D7). Distinct from the 256 total.
pub const MAX_CHANGED: usize = 64;
/// Byte cap per rendered line, after escaping.
pub const MAX_LINE_BYTES: usize = 8 * 1024;
/// Byte cap on the whole rendered diff.
pub const MAX_DIFF_BYTES: usize = 256 * 1024;

/// Why a proposal's review diff was refused rather than truncated (spec §D7).
#[derive(Debug, PartialEq, Eq)]
pub enum DiffError {
    /// More than `MAX_CHANGED` entries changed (the count).
    TooManyChanges(usize),
    /// One rendered line exceeds `MAX_LINE_BYTES`.
    LineTooLong,
    /// The whole rendering exceeds `MAX_DIFF_BYTES`.
    DiffTooLong,
}

/// The escaped review diff of a proposal against its verified base.
pub struct Diff {
    /// Changed entries, for the D7 cap.
    pub changed: usize,
    /// Whether any signed field changed at all, including the delays. A
    /// delay-only edit has `changed == 0` but `has_change == true`, so it is
    /// still committable (reviewer L1).
    pub has_change: bool,
    /// The full escaped diff, shown verbatim under the panel's Details.
    pub rendered: String,
    /// What the change means, in plain language: one row per app that will
    /// open at login, and the ones that no longer will. Shown verbatim.
    pub summary: String,
    /// The one-line credential-prompt text ([`MAX_PROMPT_BYTES`]): the check
    /// code the summary also shows, then what changes. Never carries a launch
    /// command.
    pub prompt: String,
}

/// Byte cap on the credential prompt. The dialog shows one line and cuts the
/// middle out of a longer one.
pub const MAX_PROMPT_BYTES: usize = 160;
/// How many new or changed apps the prompt names, and how much of each name or
/// program word.
const PROMPT_NAMES: usize = 2;
const PROMPT_NAME_CHARS: usize = 16;

/// A name or program word for the prompt: cut short, then quoted and escaped.
/// `$` is escaped too, because polkit expands `$(key)` in a message, and `<`
/// and `&`, because an agent may read markup.
fn prompt_word(full: &str) -> String {
    let mut short: String = full.chars().take(PROMPT_NAME_CHARS).collect();
    if short.len() < full.len() {
        short.push_str("...");
    }
    let quoted = q(&short)
        .replace('$', "\\x24")
        .replace('<', "\\x3c")
        .replace('&', "\\x26");
    // Escapes can make a short word long; such a word is not worth reading.
    if quoted.len() > 2 * PROMPT_NAME_CHARS {
        return "\"?\"".to_owned();
    }
    quoted
}

fn prompt_name(e: &Entry) -> String {
    prompt_word(name(e))
}

/// A program word for the prompt: escaped like a name, then cut at a whole
/// escape to fit, so no choice of characters hides it.
fn prompt_program_word(full: &str) -> String {
    let cap = 2 * PROMPT_NAME_CHARS - 2;
    let units: Vec<String> = full
        .chars()
        .map(|c| {
            escape(c.encode_utf8(&mut [0; 4]))
                .replace('$', "\\x24")
                .replace('<', "\\x3c")
                .replace('&', "\\x26")
        })
        .collect();
    let mut inner = String::new();
    if units.iter().map(String::len).sum::<usize>() <= cap {
        inner = units.concat();
    } else {
        for u in &units {
            if inner.len() + u.len() + 3 > cap {
                break;
            }
            inner.push_str(u);
        }
        inner.push_str("...");
    }
    format!("\"{inner}\"")
}

/// The program a pin runs at login: the last path part of the signed argv's
/// first word.
fn prompt_program(e: &Entry) -> String {
    let argv0 = relaunch_desktop::split_canonical_exec(&e.exec)
        .into_iter()
        .next()
        .unwrap_or_default();
    prompt_program_word(argv0.rsplit('/').next().unwrap_or_default())
}

/// One new or changed app on the prompt line: its name (or `"?"` when names
/// are cut to fit), then the program it will run if that is new, and whether
/// its folder changed.
fn runs_new_program(a: &App<'_>) -> bool {
    a.mark == Mark::New || a.changes.contains(&"command")
}

fn prompt_app(a: &App<'_>, named: bool) -> String {
    let mut parts = Vec::new();
    if runs_new_program(a) {
        parts.push(format!("command: {}", prompt_program(a.entry)));
    }
    if a.changes.contains(&"folder") {
        parts.push("folder".to_owned());
    }
    let n = if named {
        prompt_name(a.entry)
    } else {
        "\"?\"".to_owned()
    };
    if parts.is_empty() {
        n
    } else {
        format!("{n} ({})", parts.join(", "))
    }
}

/// The credential prompt. The check code comes first, so nothing in a name can
/// stand in for it. A new app, or one whose command changed, shows the program
/// it will run; those apps come first, names are cut before programs, and
/// apps before counts.
fn prompt(code: &str, opens: &[App<'_>], stops: usize, delays_changed: bool) -> String {
    let plural = if opens.len() == 1 { "" } else { "s" };
    let mut out = format!(
        "Relaunch {code}: opens {} app{plural} at login",
        opens.len()
    );
    if stops > 0 {
        let _ = write!(out, ", stops {stops}");
    }
    if delays_changed {
        out.push_str(", new delays");
    }
    let mut touched: Vec<&App<'_>> = opens.iter().filter(|a| a.mark != Mark::Same).collect();
    if touched.is_empty() {
        return out;
    }
    touched.sort_by_key(|a| !runs_new_program(a));
    for shown in (1..=touched.len().min(PROMPT_NAMES)).rev() {
        for named in [true, false] {
            let apps: Vec<String> = touched
                .iter()
                .take(shown)
                .map(|a| prompt_app(a, named))
                .collect();
            if !named && apps.iter().all(|a| a == "\"?\"") {
                continue;
            }
            let mut line = format!("{out}; new or changed: {}", apps.join(", "));
            if touched.len() > shown {
                let _ = write!(line, " and {} more", touched.len() - shown);
            }
            if line.len() <= MAX_PROMPT_BYTES {
                return line;
            }
        }
    }
    let _ = write!(out, "; {} new or changed", touched.len());
    out
}

/// Escape a value so nothing it contains can forge or reorder structure in the
/// review surface: C0/C1 controls, DEL, backslash, and any non-ASCII byte (incl.
/// bidi/format controls, which `relaunch-core` already rejects in a signed
/// field but which may still appear while diffing a rejected proposal) become
/// visible `\xNN` / `\u{...}` escapes.
#[must_use]
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let cp = c as u32;
        match c {
            '\\' => out.push_str("\\\\"),
            // A quote is escaped so it cannot close a quoted field early; this is
            // what makes a quoted value's bytes unambiguous (reviewer H2).
            '"' => out.push_str("\\x22"),
            ' '..='~' => out.push(c),
            _ if cp < 0x100 => {
                let _ = write!(out, "\\x{cp:02x}");
            }
            _ => {
                let _ = write!(out, "\\u{{{cp:04x}}}");
            }
        }
    }
    out
}

/// A string field, always quoted and escaped, so two different values can never
/// render to the same bytes (reviewer H2).
fn q(s: &str) -> String {
    format!("\"{}\"", escape(s))
}

fn fmt_entry(e: &Entry) -> String {
    let float = match e.float {
        Some(true) => "float",
        Some(false) => "tile",
        None => "unknown",
    };
    // Every string field is quoted (class/windowClass/label/exec/launcher); the
    // rest are fixed keywords, numbers or hex. `label` is included (reviewer H2).
    format!(
        "class={} window={} label={} ws={} geom={} src={:?} prov={:?} enabled={} exec={} cwd={} launcher={} sha256={}",
        q(&e.class),
        q(&e.window_class),
        q(&e.label),
        e.workspace,
        float,
        e.exec_source,
        e.provenance,
        e.enabled,
        q(&e.exec),
        e.cwd.as_deref().map_or_else(|| "-".to_owned(), q),
        q(&e.launcher.path),
        e.launcher.sha256,
    )
}

/// What a reviewer calls an entry: its label, or its window class without
/// one. Never its pin id.
fn name(e: &Entry) -> &str {
    if e.label.is_empty() {
        &e.window_class
    } else {
        &e.label
    }
}

/// How an app compares with the base.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Same,
    New,
    Changed,
    Removed,
}

/// One app in the summary, in panel order (workspace, then name).
struct App<'a> {
    entry: &'a Entry,
    mark: Mark,
    /// What differs from the base, for [`Mark::Changed`].
    changes: Vec<&'static str>,
}

fn by_workspace(mut apps: Vec<App<'_>>) -> Vec<App<'_>> {
    apps.sort_by(|a, b| {
        (a.entry.workspace, name(a.entry), &a.entry.class).cmp(&(
            b.entry.workspace,
            name(b.entry),
            &b.entry.class,
        ))
    });
    apps
}

/// What changed between two versions of a pin, in a word or two each. Never a
/// value: commands and folders are only in the diff.
fn changes(old: &Entry, new: &Entry) -> Vec<&'static str> {
    let mut out = Vec::new();
    if old.exec != new.exec {
        out.push("command");
    }
    if old.cwd != new.cwd {
        out.push("folder");
    }
    if old.workspace != new.workspace {
        out.push("workspace");
    }
    if old.float != new.float {
        out.push(match new.float {
            Some(true) => "now floating",
            Some(false) => "now tiled",
            None => "floating or tiled not set",
        });
    }
    if old.label != new.label {
        out.push("name");
    }
    if old.window_class != new.window_class {
        out.push("window class");
    }
    // The launcher file follows the fields above; alone, or with where the
    // command came from, it is for the diff to show.
    if out.is_empty() {
        out.push("see Details");
    }
    out
}

/// `entry`, marked with what differs between `old` and `new` besides whether
/// the app opens.
fn compared<'a>(entry: &'a Entry, old: &Entry, new: &Entry) -> App<'a> {
    let same = Entry {
        enabled: old.enabled,
        ..new.clone()
    } == *old;
    App {
        entry,
        mark: if same { Mark::Same } else { Mark::Changed },
        changes: if same { Vec::new() } else { changes(old, new) },
    }
}

/// The apps the proposal opens at login, those the base opened that it no
/// longer does, and the changed ones that open in neither. Every changed entry
/// is in one of them.
fn apps<'a>(
    old: &BTreeMap<&str, &'a Entry>,
    new: &BTreeMap<&str, &'a Entry>,
) -> (Vec<App<'a>>, Vec<App<'a>>, Vec<App<'a>>) {
    let opens = new
        .values()
        .filter(|e| e.enabled)
        .map(|e| {
            let mark = match old.get(e.class.as_str()) {
                Some(b) if b == e => Mark::Same,
                Some(b) if b.enabled => Mark::Changed,
                _ => Mark::New,
            };
            let changes = match old.get(e.class.as_str()) {
                Some(b) if mark == Mark::Changed => changes(b, e),
                _ => Vec::new(),
            };
            App {
                entry: e,
                mark,
                changes,
            }
        })
        .collect();
    let stops = old
        .values()
        .filter(|e| e.enabled && !new.get(e.class.as_str()).is_some_and(|n| n.enabled))
        .map(|e| match new.get(e.class.as_str()) {
            Some(n) => compared(e, e, n),
            None => App {
                entry: e,
                mark: Mark::Same,
                changes: Vec::new(),
            },
        })
        .collect();
    let marked = |entry, mark| App {
        entry,
        mark,
        changes: Vec::new(),
    };
    let mut off: Vec<App<'a>> = new
        .values()
        .filter(|e| !e.enabled)
        .filter_map(|e| match old.get(e.class.as_str()) {
            None => Some(marked(*e, Mark::New)),
            Some(b) if b.enabled => None,
            Some(b) => Some(compared(e, b, e)).filter(|a| a.mark != Mark::Same),
        })
        .collect();
    off.extend(
        old.values()
            .filter(|e| !e.enabled && !new.contains_key(e.class.as_str()))
            .map(|e| marked(*e, Mark::Removed)),
    );
    (by_workspace(opens), by_workspace(stops), by_workspace(off))
}

/// The launch delays, before and after: `(pre, post)` in milliseconds.
type Delays = ((u32, u32), (u32, u32));

fn summary(
    opens: &[App<'_>],
    stops: &[App<'_>],
    off: &[App<'_>],
    delays: Option<Delays>,
) -> Vec<String> {
    let row = |a: &App<'_>| {
        let mark = match a.mark {
            Mark::Same => String::new(),
            Mark::New => " (new)".to_owned(),
            Mark::Changed => format!(" (changed: {})", a.changes.join(", ")),
            Mark::Removed => " (removed)".to_owned(),
        };
        format!(
            "  {} \u{2014} workspace {}{mark}",
            escape(name(a.entry)),
            a.entry.workspace
        )
    };
    let mut lines = Vec::new();
    if opens.is_empty() {
        lines.push("Relaunch will open no apps at login.".to_string());
    } else {
        lines.push(format!(
            "Relaunch will open {} {} at login:",
            if opens.len() == 1 { "this" } else { "these" },
            if opens.len() == 1 {
                "app".to_string()
            } else {
                format!("{} apps", opens.len())
            }
        ));
        lines.extend(opens.iter().map(row));
    }
    if !stops.is_empty() {
        lines.push("It will no longer open:".to_string());
        lines.extend(stops.iter().map(row));
    }
    if !off.is_empty() {
        lines.push("Also changed, but not opened at login:".to_string());
        lines.extend(off.iter().map(row));
    }
    if let Some(((was_pre, was_post), (pre, post))) = delays {
        lines.push(format!(
            "Launch delays: {pre} ms before, {post} ms after (was {was_pre} ms, {was_post} ms)"
        ));
    }
    lines
}

fn index(cfg: &SignedConfig) -> BTreeMap<&str, &Entry> {
    cfg.entries.iter().map(|e| (e.class.as_str(), e)).collect()
}

/// Compute the full escaped diff base -> proposal, enforcing the D7 caps.
/// `code` is the check code (`txn::check_code`) that ties the review and the
/// credential prompt to the bytes that will be signed. `has_change == false` means nothing to authorize.
///
/// # Errors
///
/// A [`DiffError`] when the change exceeds a D7 cap; the proposal must
/// be split into smaller transactions.
pub fn compute(
    base: &SignedConfig,
    proposal: &SignedConfig,
    code: &str,
) -> Result<Diff, DiffError> {
    let old = index(base);
    let new = index(proposal);

    let mut lines: Vec<String> = Vec::new();

    // The delays are signed scheduling; show them when they change.
    let was = (base.pre_launch_ms, base.post_launch_ms);
    let now = (proposal.pre_launch_ms, proposal.post_launch_ms);
    let delays_changed = was != now;
    if was.0 != now.0 {
        lines.push(format!("~ preLaunchMs {} -> {}", was.0, now.0));
    }
    if was.1 != now.1 {
        lines.push(format!("~ postLaunchMs {} -> {}", was.1, now.1));
    }

    let mut classes: Vec<&str> = old.keys().chain(new.keys()).copied().collect();
    classes.sort_unstable();
    classes.dedup();

    let mut changed = 0usize;
    for class in classes {
        match (old.get(class), new.get(class)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                changed += 1;
                lines.push(format!("~ {}", fmt_entry(a)));
                lines.push(format!("  -> {}", fmt_entry(b)));
            }
            (None, Some(b)) => {
                changed += 1;
                lines.push(format!("+ {}", fmt_entry(b)));
            }
            (Some(a), None) => {
                changed += 1;
                lines.push(format!("- {}", fmt_entry(a)));
            }
            (None, None) => unreachable!(),
        }
    }

    if changed > MAX_CHANGED {
        return Err(DiffError::TooManyChanges(changed));
    }
    let (opens, stops, off) = apps(&old, &new);
    let mut summary_lines = vec![format!(
        "Check code: {code}. The system dialog must show the same code."
    )];
    summary_lines.extend(summary(
        &opens,
        &stops,
        &off,
        delays_changed.then_some((was, now)),
    ));
    for l in lines.iter().chain(&summary_lines) {
        if l.len() > MAX_LINE_BYTES {
            return Err(DiffError::LineTooLong);
        }
    }
    let has_change = changed > 0 || delays_changed;
    let header = format!("Relaunch: {changed} login-start change(s) [{code}]\n");
    let rendered = header + &lines.join("\n");
    let summary = summary_lines.join("\n");
    if rendered.len() + summary.len() > MAX_DIFF_BYTES {
        return Err(DiffError::DiffTooLong);
    }
    Ok(Diff {
        changed,
        has_change,
        rendered,
        summary,
        prompt: prompt(code, &opens, stops.len(), delays_changed),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use relaunch_core::{ExecSource, Launcher, Provenance};

    fn entry(class: &str, label: &str, exec: &str, enabled: bool) -> Entry {
        Entry {
            launcher: Launcher {
                path: format!("/home/u/.config/omarchy-relaunch/launchers/{class}.desktop"),
                sha256: "0".repeat(64),
            },
            class: class.into(),
            window_class: "app".into(),
            workspace: 1,
            float: None,
            label: label.into(),
            exec: exec.into(),
            exec_source: ExecSource::DesktopFile,
            provenance: Provenance::None,
            cwd: None,
            enabled,
        }
    }

    #[test]
    fn a_name_is_kept_up_to_twice_its_length_once_escaped() {
        // 2 quotes + 10 letters + 4 `$` at 4 bytes + 2 `\` at 2 bytes = 32.
        let fits = entry("relauncher-a", "$$$$\\\\aaaaaaaaaa", "x", true);
        assert_eq!(prompt_name(&fits).len(), 2 * PROMPT_NAME_CHARS);
        // One more backslash in place of a letter: 33.
        let over = entry("relauncher-a", "$$$$\\\\\\aaaaaaaaa", "x", true);
        assert_eq!(prompt_name(&over), "\"?\"");
    }

    #[test]
    fn the_prompt_names_stops_only_when_there_are_some() {
        let e = entry("relauncher-a", "A", "x", true);
        let opens = [App {
            entry: &e,
            mark: Mark::New,
            changes: Vec::new(),
        }];
        assert!(!prompt("AB12", &opens, 0, false).contains("stops"));
        assert!(prompt("AB12", &opens, 2, false).contains(", stops 2"));
    }

    #[test]
    fn an_app_that_did_not_open_before_is_new_without_a_change_list() {
        let was = entry("relauncher-a", "A", "old", false);
        let now = entry("relauncher-a", "A", "new", true);
        let old = BTreeMap::from([("relauncher-a", &was)]);
        let new = BTreeMap::from([("relauncher-a", &now)]);
        let (opens, _, _) = apps(&old, &new);
        assert_eq!(opens.len(), 1);
        assert!(opens[0].mark == Mark::New && opens[0].changes.is_empty());
    }
}
