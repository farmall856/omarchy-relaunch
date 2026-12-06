//! What a boot did, and where each app's window ended up (spec §8). Written
//! to `last-boot.json` and `last-boot.log` for the panel, `relaunch last-boot`
//! and `relaunch last-session --diff`.
//!
//! Per launch: `status` says whether it started (`started`, `reused` for a
//! window its app's earlier launch opened, `not_found`, `failed`,
//! `verify-failed`), and `outcome` where its window went —
//! `placed` (on the pinned workspace), `misplaced` (on another; the actual
//! workspace is named), `no-show` (no window of its class appeared in time)
//! or `unmatched` (the window list could not be read before launching, so
//! only a window of the launch's own process could be taken, and none was).
//! A window recognised by the launch's own pid instead, because its class is
//! not the pinned one, also names the class it had (`seenClass`). A launch
//! whose process had exited by the end of the boot says how (`exit`), and
//! every launch that did not end on its workspace says why, in words, as
//! `problem`.
//! The boot's own `outcome` is `landed` only when every launch was placed.

use std::fmt::Write as _;

use serde::Deserialize;
use serde_json::{json, Value};

/// One launch attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// The entry's pin id.
    pub class: String,
    /// The window class its window is recognised by.
    pub window_class: String,
    /// The entry's display name.
    pub label: String,
    /// The pinned workspace.
    pub workspace: u32,
    /// Floating (`true`) or tiled (`false`) as captured, when known.
    pub float: Option<bool>,
    /// The command, as signed.
    pub exec: String,
    /// `started`, `reused` (given a window its app's earlier launch opened,
    /// so nothing was launched), `not_found`, `failed` or `verify-failed`.
    pub status: &'static str,
    /// The spawned process, when it started.
    pub pid: Option<u32>,
    /// Why it did not start.
    pub error: Option<String>,
    /// Where its window went; `None` for a launch that did not start.
    pub placement: Option<Placement>,
    /// How its process ended, when it had by the end of the boot.
    pub exit: Option<Exit>,
}

/// How a launched process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// It exited with this status.
    Code(i32),
    /// A signal ended it.
    Signal(i32),
}

impl Exit {
    /// How a finished process ended, by its wait status.
    #[must_use]
    pub fn of(status: std::process::ExitStatus) -> Option<Self> {
        use std::os::unix::process::ExitStatusExt as _;
        status
            .code()
            .map(Self::Code)
            .or_else(|| status.signal().map(Self::Signal))
    }

    /// The exit, in words: the status and, for the shell's own two, what it
    /// means.
    #[must_use]
    pub fn describe(self) -> String {
        match self {
            Self::Code(126) => {
                "exited with status 126 (a program it runs is not executable)".to_owned()
            }
            Self::Code(127) => {
                "exited with status 127 (a program it runs was not found)".to_owned()
            }
            Self::Code(c) => format!("exited with status {c}"),
            Self::Signal(s) => format!("was ended by signal {s}"),
        }
    }

    fn to_json(self) -> Value {
        match self {
            Self::Code(c) => json!({ "code": c }),
            Self::Signal(s) => json!({ "signal": s }),
        }
    }
}

/// Where a launch's window ended up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// The window, once one was recognised.
    pub address: Option<String>,
    /// Its workspace when the boot finished.
    pub actual_workspace: Option<i64>,
    /// `placed`, `misplaced`, `no-show` or `unmatched`.
    pub outcome: &'static str,
    /// The class the window had, when it was recognised by the launch's pid
    /// because no window of the pinned class appeared.
    pub seen_class: Option<String>,
}

impl Launch {
    /// Whether the launch's window is on its pinned workspace.
    #[must_use]
    pub fn placed(&self) -> bool {
        self.placement
            .as_ref()
            .is_some_and(|p| p.outcome == "placed")
    }

    /// Why the launch did not end with its window on its workspace, in
    /// words; `None` when it did.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        if self.placed() {
            return None;
        }
        let Some(p) = &self.placement else {
            let why = self.error.as_deref().unwrap_or("unknown error");
            let said = match self.status {
                "not_found" => format!("it did not start: {why}"),
                "verify-failed" => format!("it was not launched: {why}"),
                _ => format!("it failed to start: {why}"),
            };
            return Some(match self.exit {
                Some(e) => format!("{said}; the command {}", e.describe()),
                None => said,
            });
        };
        if p.outcome == "unmatched" {
            let said = "the window list could not be read before launching, so a window was \
                        taken only from the process this launch started, and none came from it; \
                        any window it opened was left where it opened";
            return Some(match self.exit {
                Some(e) => format!("{said}; the command {}", e.describe()),
                None => said.to_owned(),
            });
        }
        if p.outcome == "misplaced" {
            return Some(match p.actual_workspace {
                Some(ws) => format!("its window is on workspace {ws}, not {}", self.workspace),
                None => "its window could not be moved to its workspace".to_owned(),
            });
        }
        let window = if p.address.is_some() {
            "its window opened, then closed"
        } else {
            "no window appeared"
        };
        Some(match self.exit {
            // Status 0 with no window of its own: often a launcher that
            // handed off to another process, which showed none.
            Some(Exit::Code(0)) => format!(
                "{window}; the command exited with status 0, so it may have handed off \
                 to another process that showed no window"
            ),
            Some(e) => format!("{window}; the command {}", e.describe()),
            None => window.to_owned(),
        })
    }

    fn to_json(&self) -> Value {
        let mut v = json!({
            "class": self.class,
            "windowClass": self.window_class,
            "label": self.label,
            "workspace": self.workspace,
            "exec": self.exec,
            "status": self.status,
            "pid": self.pid,
            "error": self.error,
            "placed": self.placed(),
        });
        if let (Some(p), Some(map)) = (&self.placement, v.as_object_mut()) {
            map.insert("address".into(), json!(p.address));
            map.insert("actualWorkspace".into(), json!(p.actual_workspace));
            map.insert("outcome".into(), json!(p.outcome));
            if let Some(seen) = &p.seen_class {
                map.insert("seenClass".into(), json!(seen));
            }
        }
        if let Some(map) = v.as_object_mut() {
            map.insert("exit".into(), self.exit.map_or(Value::Null, Exit::to_json));
            map.insert("problem".into(), json!(self.problem()));
        }
        v
    }
}

/// A window, as placement needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    /// The compositor's address for it (`0x…`).
    pub address: String,
    /// Its current class.
    pub class: String,
    /// The class it mapped with.
    pub initial_class: String,
    /// Its workspace.
    pub workspace: Option<i64>,
    /// Whether it floats, when reported.
    pub floating: Option<bool>,
    /// The process the compositor attributes it to, when reported and
    /// positive.
    pub pid: Option<u32>,
}

impl Window {
    /// Whether this is a window of `window_class`: by the class it mapped
    /// with, or its current one (an app may rename itself after mapping).
    #[must_use]
    pub fn is_of(&self, window_class: &str) -> bool {
        self.initial_class == window_class || self.class == window_class
    }
}

/// Decode `hyprctl clients -j`; `None` unless it is a JSON array of clients.
#[must_use]
pub fn parse_clients(bytes: &[u8]) -> Option<Vec<Window>> {
    #[derive(Deserialize)]
    struct Ws {
        #[serde(default)]
        id: Option<i64>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        #[serde(default)]
        address: Option<String>,
        #[serde(default)]
        class: Option<String>,
        #[serde(default)]
        initial_class: Option<String>,
        #[serde(default)]
        workspace: Option<Ws>,
        #[serde(default)]
        floating: Option<bool>,
        #[serde(default)]
        pid: Option<Value>,
    }
    let raw: Vec<Raw> = serde_json::from_slice(bytes).ok()?;
    Some(
        raw.into_iter()
            .map(|r| Window {
                address: r.address.unwrap_or_default(),
                class: r.class.unwrap_or_default(),
                initial_class: r.initial_class.unwrap_or_default(),
                workspace: r.workspace.and_then(|w| w.id),
                floating: r.floating,
                pid: r
                    .pid
                    .and_then(|p| p.as_u64())
                    .and_then(|p| u32::try_from(p).ok())
                    .filter(|&p| p > 0),
            })
            .collect(),
    )
}

/// A finished boot.
#[derive(Clone, Debug)]
pub struct Record {
    /// When it started (ISO 8601).
    pub started_at: String,
    /// `landed`, `launched` (not every window placed), `disabled`, `skipped`,
    /// `unverified` or `schema-upgrade-needed`.
    pub outcome: &'static str,
    /// Why, for anything but `landed`/`launched`.
    pub reason: String,
    /// The signed pre-launch delay, as honoured.
    pub pre_launch_ms: u32,
    /// The signed post-launch delay, as honoured.
    pub post_launch_ms: u32,
    /// Each launch.
    pub launches: Vec<Launch>,
}

impl Record {
    /// `last-boot.json`'s body.
    #[must_use]
    pub fn json(&self) -> String {
        let doc = json!({
            "startedAt": self.started_at,
            "outcome": self.outcome,
            "reason": self.reason,
            "preLaunchMs": self.pre_launch_ms,
            "postLaunchMs": self.post_launch_ms,
            "launches": self.launches.iter().map(Launch::to_json).collect::<Vec<_>>(),
        });
        format!(
            "{}\n",
            serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_owned())
        )
    }

    /// `last-boot.log`: the record for a person.
    #[must_use]
    pub fn log(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "relaunch boot  {}", self.started_at);
        let _ = writeln!(out, "outcome: {}", self.outcome);
        if !self.launches.is_empty() {
            let placed = self.launches.iter().filter(|l| l.placed()).count();
            let misplaced = self
                .launches
                .iter()
                .filter(|l| {
                    l.placement
                        .as_ref()
                        .is_some_and(|p| p.outcome == "misplaced")
                })
                .count();
            let unmatched = self
                .launches
                .iter()
                .filter(|l| {
                    l.placement
                        .as_ref()
                        .is_some_and(|p| p.outcome == "unmatched")
                })
                .count();
            let unopened = self.launches.len() - placed - misplaced - unmatched;
            let mut notes = Vec::new();
            if unopened > 0 {
                notes.push(format!("{unopened} did not open"));
            }
            if unmatched > 0 {
                notes.push(format!("{unmatched} not matched to a window"));
            }
            if misplaced > 0 {
                notes.push(format!("{misplaced} on another workspace"));
            }
            let _ = write!(out, "placed:  {placed} of {}", self.launches.len());
            if !notes.is_empty() {
                let _ = write!(out, " ({}; see below)", notes.join(", "));
            }
            out.push('\n');
        }
        if !self.reason.is_empty() {
            let _ = writeln!(out, "reason:  {}", self.reason);
        }
        let _ = writeln!(
            out,
            "delays:  {} ms before, {} ms after",
            self.pre_launch_ms, self.post_launch_ms
        );
        if !self.launches.is_empty() {
            out.push_str("\nlaunches:\n");
            for l in &self.launches {
                let pid = l.pid.map_or_else(|| "-".to_owned(), |p| p.to_string());
                let name = if l.label.is_empty() {
                    &l.window_class
                } else {
                    &l.label
                };
                let _ = write!(out, "  ws {}  {name}  {}  pid={pid}", l.workspace, l.status);
                if let Some(p) = &l.placement {
                    match (p.outcome, p.actual_workspace) {
                        ("misplaced", Some(ws)) => {
                            let _ = write!(out, "  MISPLACED on ws {ws}");
                        }
                        ("misplaced", None) => out.push_str("  MISPLACED"),
                        ("no-show", _) => {
                            let why = l.problem().unwrap_or_default();
                            let _ = write!(out, "  NO-SHOW ({why})");
                        }
                        ("unmatched", _) => {
                            let why = l.problem().unwrap_or_default();
                            let _ = write!(out, "  UNMATCHED ({why})");
                        }
                        _ => out.push_str("  placed"),
                    }
                    if let Some(seen) = &p.seen_class {
                        let _ = write!(out, "  CLASS NOW {seen}");
                    }
                }
                let _ = write!(out, "  {}", l.exec);
                if let Some(e) = &l.error {
                    let _ = write!(out, "  ({e})");
                }
                out.push('\n');
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(name: &str, workspace: u32, outcome: Option<(&'static str, Option<i64>)>) -> Launch {
        Launch {
            class: format!("relauncher-{name}"),
            window_class: name.into(),
            label: String::new(),
            workspace,
            float: None,
            exec: name.to_lowercase(),
            status: "started",
            pid: Some(10),
            error: None,
            placement: outcome.map(|(outcome, actual_workspace)| Placement {
                address: Some("0xa".into()),
                actual_workspace,
                outcome,
                seen_class: None,
            }),
            exit: None,
        }
    }

    #[test]
    fn clients_are_read_with_address_and_both_classes() {
        let w = parse_clients(
            br#"[{"address":"0x5a","class":"brave-browser","initialClass":"Brave",
                  "workspace":{"id":3},"floating":true},{"workspace":{}}]"#,
        )
        .unwrap();
        assert_eq!(
            w[0],
            Window {
                address: "0x5a".into(),
                class: "brave-browser".into(),
                initial_class: "Brave".into(),
                workspace: Some(3),
                floating: Some(true),
                pid: None,
            }
        );
        assert!(w[0].is_of("Brave") && w[0].is_of("brave-browser") && !w[0].is_of("foot"));
        assert_eq!(w[1].workspace, None);
        assert!(parse_clients(b"{}").is_none());
    }

    #[test]
    fn a_client_pid_is_kept_only_when_it_is_a_positive_integer() {
        let w = parse_clients(
            br#"[{"address":"0x1","pid":1543},{"address":"0x2","pid":0},
                 {"address":"0x3","pid":-1},{"address":"0x4","pid":"12"},
                 {"address":"0x5","pid":99999999999},{"address":"0x6"}]"#,
        )
        .unwrap();
        let pids: Vec<_> = w.iter().map(|w| w.pid).collect();
        assert_eq!(pids, [Some(1543), None, None, None, None, None]);
    }

    #[test]
    fn the_log_and_record_carry_each_verdict() {
        let mut gone = launch("Gone", 4, None);
        gone.status = "verify-failed";
        gone.pid = None;
        gone.error = Some("launcher-changed".into());
        let mut named = launch("Here", 1, Some(("placed", Some(1))));
        named.label = "Here App".into();
        let mut late = launch("Late", 3, Some(("no-show", None)));
        if let Some(p) = late.placement.as_mut() {
            p.address = None;
        }
        let mut closed = launch("Closed", 6, Some(("no-show", None)));
        closed.exit = Some(Exit::Code(127));
        let rec = Record {
            started_at: "2026-10-22T08:00:00+01:00".into(),
            outcome: "launched",
            reason: String::new(),
            pre_launch_ms: 0,
            post_launch_ms: 500,
            launches: vec![
                named,
                launch("Moved", 2, Some(("misplaced", Some(5)))),
                late,
                gone,
                closed,
            ],
        };
        assert_eq!(
            rec.log(),
            "relaunch boot  2026-10-22T08:00:00+01:00\noutcome: launched\n\
             placed:  1 of 5 (3 did not open, 1 on another workspace; see below)\n\
             delays:  0 ms before, 500 ms after\n\nlaunches:\n\
             \x20 ws 1  Here App  started  pid=10  placed  here\n\
             \x20 ws 2  Moved  started  pid=10  MISPLACED on ws 5  moved\n\
             \x20 ws 3  Late  started  pid=10  NO-SHOW (no window appeared)  late\n\
             \x20 ws 4  Gone  verify-failed  pid=-  gone  (launcher-changed)\n\
             \x20 ws 6  Closed  started  pid=10  NO-SHOW (its window opened, then closed; \
             the command exited with status 127 (a program it runs was not found))  closed\n"
        );
        let v: Value = serde_json::from_str(&rec.json()).unwrap();
        assert_eq!(
            (v["preLaunchMs"].clone(), v["postLaunchMs"].clone()),
            (json!(0), json!(500))
        );
        assert_eq!(v["launches"][0]["placed"], true);
        assert_eq!(v["launches"][0]["label"], "Here App");
        assert_eq!(v["launches"][1]["outcome"], "misplaced");
        assert_eq!(v["launches"][1]["actualWorkspace"], 5);
        assert_eq!(v["launches"][2]["outcome"], "no-show");
        assert_eq!(v["launches"][3]["placed"], false);
        assert_eq!(v["launches"][3]["outcome"], Value::Null);
        assert_eq!(v["launches"][3]["windowClass"], "Gone");
        assert_eq!(v["launches"][0]["problem"], Value::Null);
        assert_eq!(v["launches"][0]["exit"], Value::Null);
        assert_eq!(
            v["launches"][1]["problem"],
            "its window is on workspace 5, not 2"
        );
        assert_eq!(v["launches"][2]["problem"], "no window appeared");
        assert_eq!(
            v["launches"][3]["problem"],
            "it was not launched: launcher-changed"
        );
        assert_eq!(v["launches"][4]["exit"], json!({ "code": 127 }));
        assert_eq!(
            v["launches"][4]["problem"],
            "its window opened, then closed; the command exited with status 127 \
             (a program it runs was not found)"
        );
    }

    #[test]
    fn the_log_counts_placed_launches_and_names_none_missing_when_all_landed() {
        let rec = |launches| Record {
            started_at: "T".into(),
            outcome: "landed",
            reason: String::new(),
            pre_launch_ms: 0,
            post_launch_ms: 0,
            launches,
        };
        let all = rec(vec![
            launch("A", 1, Some(("placed", Some(1)))),
            launch("B", 2, Some(("placed", Some(2)))),
        ]);
        assert!(
            all.log().contains("\nplaced:  2 of 2\ndelays:"),
            "{}",
            all.log()
        );
        assert!(!rec(Vec::new()).log().contains("placed:"));
    }

    #[test]
    fn a_wait_status_is_read_as_its_exit_code_or_signal() {
        use std::os::unix::process::ExitStatusExt as _;
        use std::process::ExitStatus;
        assert_eq!(
            Exit::of(ExitStatus::from_raw(127 << 8)),
            Some(Exit::Code(127))
        );
        assert_eq!(Exit::of(ExitStatus::from_raw(0)), Some(Exit::Code(0)));
        assert_eq!(Exit::of(ExitStatus::from_raw(9)), Some(Exit::Signal(9)));
    }

    #[test]
    fn an_exit_is_described_by_its_status_or_signal() {
        let said = |e: Exit| e.describe();
        assert_eq!(said(Exit::Code(1)), "exited with status 1");
        assert_eq!(said(Exit::Code(0)), "exited with status 0");
        assert_eq!(
            said(Exit::Code(126)),
            "exited with status 126 (a program it runs is not executable)"
        );
        assert_eq!(said(Exit::Signal(9)), "was ended by signal 9");
        let mut l = launch("Quit", 2, Some(("no-show", None)));
        if let Some(p) = l.placement.as_mut() {
            p.address = None;
        }
        l.exit = Some(Exit::Signal(9));
        assert_eq!(
            l.problem().as_deref(),
            Some("no window appeared; the command was ended by signal 9")
        );
        l.exit = Some(Exit::Code(0));
        assert_eq!(
            l.problem().as_deref(),
            Some(
                "no window appeared; the command exited with status 0, so it may have \
                 handed off to another process that showed no window"
            )
        );
        let mut quick = launch("Quick", 2, None);
        quick.status = "failed";
        quick.error = Some("process exited immediately".into());
        quick.exit = Some(Exit::Code(127));
        assert_eq!(
            quick.problem().as_deref(),
            Some(
                "it failed to start: process exited immediately; the command exited with \
                 status 127 (a program it runs was not found)"
            )
        );
        let mut failed = launch("Nope", 2, None);
        failed.status = "not_found";
        failed.error = Some("nope: not on PATH".into());
        assert_eq!(
            failed.problem().as_deref(),
            Some("it did not start: nope: not on PATH")
        );
        failed.status = "failed";
        assert_eq!(
            failed.problem().as_deref(),
            Some("it failed to start: nope: not on PATH")
        );
    }

    #[test]
    fn a_reason_is_logged_only_when_there_is_one() {
        let rec = Record {
            started_at: "T".into(),
            outcome: "disabled",
            reason: "disabled flag present".into(),
            pre_launch_ms: 0,
            post_launch_ms: 0,
            launches: Vec::new(),
        };
        assert_eq!(
            rec.log(),
            "relaunch boot  T\noutcome: disabled\nreason:  disabled flag present\ndelays:  0 ms before, 0 ms after\n"
        );
    }
}

/// Seconds since the epoch as ISO 8601 UTC (`2026-10-22T13:00:00+00:00`): the
/// fallback when the local clock cannot be formatted.
#[must_use]
pub fn iso_utc(secs: u64) -> String {
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm), proleptic Gregorian.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod clock_tests {
    use super::iso_utc;

    #[test]
    fn utc_formatting() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso_utc(951_782_400), "2000-02-29T00:00:00+00:00");
        assert_eq!(iso_utc(1_792_674_000), "2026-10-22T13:00:00+00:00");
    }
}
