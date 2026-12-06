//! Chunk-2 tests for the review diff: escaping of dangerous characters and the
//! D7 caps (refuse, never truncate).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap/index is a failed assertion"
)]

use relaunch_core::{Entry, ExecSource, Launcher, Provenance, SignedConfig, SIGNED_SCHEMA_VERSION};
use relaunchd::diff::{compute, escape, DiffError, MAX_CHANGED, MAX_PROMPT_BYTES};

fn cfg(entries: Vec<Entry>) -> SignedConfig {
    SignedConfig {
        v: SIGNED_SCHEMA_VERSION,
        uid: 1000,
        user: "laytonf".into(),
        gen: 0,
        pre_launch_ms: 0,
        post_launch_ms: 500,
        entries,
    }
}

/// A deterministic pin id for a readable test name (FNV-1a), so a test names
/// apps the way a reviewer sees them while the signed key stays a real id.
fn pin(name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("relauncher-{h:016x}")
}

fn launcher(id: &str) -> Launcher {
    Launcher {
        path: format!("/home/laytonf/.config/omarchy-relaunch/launchers/{id}.desktop"),
        sha256: "ab".repeat(32),
    }
}

fn e(name: &str) -> Entry {
    Entry {
        class: pin(name),
        window_class: name.into(),
        workspace: 1,
        float: None,
        label: String::new(),
        exec: format!("run-{name}"),
        exec_source: ExecSource::OverridesTable,
        provenance: Provenance::None,
        launcher: launcher(&pin(name)),
        cwd: None,
        enabled: true,
    }
}

#[test]
fn escape_renders_controls_and_bidi_visibly() {
    assert_eq!(escape("a\tb"), "a\\x09b");
    assert_eq!(escape("x\u{202e}y"), "x\\u{202e}y");
    assert_eq!(escape("c:\\path"), "c:\\\\path");
    assert_eq!(escape("plain text-1/2"), "plain text-1/2");
}

#[test]
fn additions_removals_and_changes_are_counted() {
    let base = cfg(vec![e("keep"), e("drop")]);
    let mut changed = e("keep");
    changed.workspace = 9;
    let prop = cfg(vec![changed, e("add")]);
    let d = compute(&base, &prop, "deadbeef").unwrap();
    assert_eq!(d.changed, 3); // keep changed, drop removed, add added
    assert!(d
        .rendered
        .contains(&format!("+ class=\"{}\" window=\"add\"", pin("add"))));
    assert!(d
        .rendered
        .contains(&format!("- class=\"{}\" window=\"drop\"", pin("drop"))));
    assert!(d
        .rendered
        .contains(&format!("~ class=\"{}\" window=\"keep\"", pin("keep"))));
}

#[test]
fn identical_entry_is_not_a_change() {
    let base = cfg(vec![e("a"), e("b")]);
    let prop = cfg(vec![e("a"), e("b")]);
    assert_eq!(compute(&base, &prop, "deadbeef").unwrap().changed, 0);
}

#[test]
fn more_than_max_changed_is_refused_not_truncated() {
    let base = cfg(vec![]);
    let entries: Vec<Entry> = (0..=MAX_CHANGED)
        .map(|i| e(&format!("app{i:03}")))
        .collect();
    let prop = cfg(entries);
    assert!(
        matches!(compute(&base, &prop, "deadbeef"), Err(DiffError::TooManyChanges(n)) if n == MAX_CHANGED + 1)
    );
}

#[test]
fn exactly_max_changed_is_allowed() {
    let base = cfg(vec![]);
    let entries: Vec<Entry> = (0..MAX_CHANGED).map(|i| e(&format!("app{i:03}"))).collect();
    let prop = cfg(entries);
    assert_eq!(
        compute(&base, &prop, "deadbeef").unwrap().changed,
        MAX_CHANGED
    );
}

#[test]
fn a_delay_change_is_shown_and_is_a_change() {
    let base = cfg(vec![e("a")]);
    let mut prop = cfg(vec![e("a")]);
    prop.pre_launch_ms = 100;
    prop.post_launch_ms = 750;
    let d = compute(&base, &prop, "deadbeef").unwrap();
    assert!(
        d.rendered.contains("~ preLaunchMs 0 -> 100"),
        "{}",
        d.rendered
    );
    assert!(
        d.rendered.contains("~ postLaunchMs 500 -> 750"),
        "{}",
        d.rendered
    );
    assert!(
        d.summary
            .ends_with("Launch delays: 100 ms before, 750 ms after (was 0 ms, 500 ms)"),
        "{}",
        d.summary
    );
    // Delay-only edit: no changed entries, but still a committable change (L1).
    assert_eq!(d.changed, 0);
    assert!(d.has_change);
}

#[test]
fn different_shell_commands_render_differently() {
    // Reviewer H2: two valid entries with different eligible commands must not
    // produce identical review text, or the review cannot tell them apart.
    fn shell(name: &str, exec: &str) -> Entry {
        Entry {
            class: pin(name),
            window_class: name.into(),
            workspace: 1,
            float: None,
            label: String::new(),
            exec: exec.into(),
            exec_source: ExecSource::OverridesTable,
            provenance: Provenance::None,
            launcher: launcher(&pin(name)),
            cwd: None,
            enabled: true,
        }
    }
    let base = cfg(vec![]);
    // Crafted so an unquoted concatenation would collide: the class/exec split
    // differs but the raw characters are arranged to look alike.
    let a = compute(&base, &cfg(vec![shell("x", "a b")]), "d")
        .unwrap()
        .rendered;
    let b = compute(&base, &cfg(vec![shell("x", "a  b")]), "d")
        .unwrap()
        .rendered;
    assert_ne!(a, b);
    // And a value containing a quote cannot forge a field boundary.
    let c = compute(
        &base,
        &cfg(vec![shell("x", "a\" enabled=true exec=\"evil")]),
        "d",
    )
    .unwrap()
    .rendered;
    assert_ne!(a, c);
    assert!(c.contains("\\x22"));
}

#[test]
fn header_carries_the_digest_short_hash() {
    let base = cfg(vec![]);
    let d = compute(&base, &cfg(vec![e("a")]), "cafebabe").unwrap();
    assert!(d
        .rendered
        .starts_with("Relaunch: 1 login-start change(s) [cafebabe]"));
}

fn app(class: &str, label: &str, ws: u32) -> Entry {
    Entry {
        label: label.into(),
        workspace: ws,
        ..e(class)
    }
}

#[test]
fn the_summary_names_every_app_that_will_open_by_label_and_workspace() {
    let mut edited = app("pass", "Proton Pass", 4);
    let base = cfg(vec![
        edited.clone(),
        app("maps", "Google Maps", 8),
        app("gone", "Old App", 2),
        app("quiet", "Quiet", 3),
    ]);
    edited.exec = "something-else".into();
    let mut off = app("quiet", "Quiet", 3);
    off.enabled = false;
    let prop = cfg(vec![
        edited,
        app("maps", "Google Maps", 8),
        app("chat.example", "", 1),
        off,
    ]);
    let d = compute(&base, &prop, "deadbeef").unwrap();
    assert_eq!(
        d.summary,
        "Check code: deadbeef. The Relaunch confirmation window shows the same code.\n\
         Relaunch will open these 3 apps at login:\n\
         \x20 chat.example \u{2014} workspace 1 (new)\n\
         \x20 Proton Pass \u{2014} workspace 4 (changed: command)\n\
         \x20 Google Maps \u{2014} workspace 8\n\
         It will no longer open:\n\
         \x20 Old App \u{2014} workspace 2\n\
         \x20 Quiet \u{2014} workspace 3"
    );
    assert!(
        !d.summary.contains("something-else"),
        "no exec in the summary"
    );
    assert_eq!(
        d.prompt,
        "Relaunch deadbeef: opens 3 apps at login, stops 2; new or changed: \"chat.example\" (command: \"run-chat.example\"), \"Proton Pass\" (command: \"something-else\")"
    );
    assert!(
        d.rendered.contains("exec=\"something-else\""),
        "the detail keeps it"
    );
}

#[test]
fn the_summary_escapes_a_label_and_lists_many_apps() {
    let d = compute(
        &cfg(vec![]),
        &cfg(vec![app("x", "A\n  Fake \u{2014} workspace 9", 1)]),
        "d",
    )
    .unwrap();
    assert_eq!(d.summary.lines().count(), 3, "{}", d.summary);
    assert!(d.summary.contains("A\\x0a  Fake"), "{}", d.summary);

    let many: Vec<Entry> = (0..20)
        .map(|i| app(&format!("c{i:02}"), &"L".repeat(300), 1))
        .collect();
    let d = compute(&cfg(vec![]), &cfg(many), "d").unwrap();
    assert!(d.prompt.ends_with(" and 18 more"), "{}", d.prompt);
    assert!(d.prompt.len() <= MAX_PROMPT_BYTES, "{}", d.prompt);
    assert_eq!(d.summary.lines().count(), 22);
}

#[test]
fn the_summary_says_when_nothing_will_open() {
    let base = cfg(vec![app("a", "A", 1)]);
    let d = compute(&base, &cfg(vec![]), "d").unwrap();
    assert_eq!(
        d.summary,
        "Check code: d. The Relaunch confirmation window shows the same code.\n\
         Relaunch will open no apps at login.\nIt will no longer open:\n  A \u{2014} workspace 1"
    );
    assert_eq!(d.prompt, "Relaunch d: opens 0 apps at login, stops 1");
}

#[test]
fn a_name_cannot_break_the_prompt() {
    let code = "0123-4567-89ab-cdef";
    let one = |label: &str| {
        compute(&cfg(vec![]), &cfg(vec![app("x", label, 1)]), code)
            .unwrap()
            .prompt
    };
    // polkit expands $(key) in a message.
    let p = one("$(polkit.msg)");
    assert!(!p.contains('$'), "{p}");
    let p = one("a\" b\nc");
    assert!(!p.contains('\n') && p.matches('"').count() == 4, "{p}");
    // The longest prompt: every part present, both names at their cap.
    let mut base = cfg((0..64).map(|i| app(&format!("o{i}"), "O", 1)).collect());
    base.pre_launch_ms = 9;
    for label in ["W".repeat(300), "\"".repeat(300), "\u{e9}".repeat(90)] {
        let many = (0..64).map(|i| app(&format!("o{i}"), &label, 1)).collect();
        let p = compute(&base, &cfg(many), code).unwrap().prompt;
        assert!(
            p.starts_with("Relaunch 0123-4567-89ab-cdef: opens 64"),
            "{p}"
        );
        assert!(
            p.is_ascii() && p.len() <= MAX_PROMPT_BYTES,
            "{} {p}",
            p.len()
        );
    }
}

#[test]
fn the_longest_prompt_fits_and_keeps_its_counts() {
    let many = |n: usize| (0..n).map(|i| app(&format!("o{i:03}"), "O", 1));
    let mut base = cfg(many(256).collect());
    base.pre_launch_ms = 9;
    let mut new: Vec<Entry> = many(200).collect();
    for e in new.iter_mut().take(8) {
        e.label = "\"aaaa\"aaaa\"aaaaaaaaa".into();
    }
    let p = compute(&base, &cfg(new), "0123-4567-89ab-cdef")
        .unwrap()
        .prompt;
    assert!(p.len() <= MAX_PROMPT_BYTES, "{} {p}", p.len());
    assert!(
        p.contains("opens 200 apps at login, stops 56, new delays"),
        "{p}"
    );
    assert!(p.ends_with(" and 7 more"), "{p}");

    let d = compute(&cfg(vec![]), &cfg(vec![app("x", "<b>a&b", 1)]), "c").unwrap();
    assert!(!d.prompt.contains(['<', '&']), "{}", d.prompt);
}

#[test]
fn the_summary_says_what_changed_and_shows_no_values() {
    let old = app("x", "App", 1);
    let says = |edit: &dyn Fn(&mut Entry)| {
        let mut new = old.clone();
        edit(&mut new);
        let d = compute(&cfg(vec![old.clone()]), &cfg(vec![new]), "c").unwrap();
        let row = d.summary.lines().last().unwrap().to_owned();
        assert!(!row.contains("secret"), "{row}");
        row.split_once("(changed: ").unwrap().1.to_owned()
    };
    assert_eq!(says(&|e| e.exec = "secret".into()), "command)");
    assert_eq!(says(&|e| e.cwd = Some("/secret".into())), "folder)");
    assert_eq!(says(&|e| e.workspace = 2), "workspace)");
    assert_eq!(says(&|e| e.float = Some(true)), "now floating)");
    assert_eq!(says(&|e| e.float = Some(false)), "now tiled)");
    assert_eq!(says(&|e| e.label = "Other".into()), "name)");
    assert_eq!(says(&|e| e.window_class = "other".into()), "window class)");
    assert_eq!(
        says(&|e| e.launcher.sha256 = "cd".repeat(32)),
        "see Details)"
    );
    assert_eq!(
        says(&|e| {
            e.float = Some(true);
            e.cwd = Some("/secret".into());
        }),
        "folder, now floating)"
    );
    let mut placed = old.clone();
    placed.float = Some(true);
    let d = compute(&cfg(vec![placed]), &cfg(vec![old.clone()]), "c").unwrap();
    assert!(
        d.summary.ends_with("(changed: floating or tiled not set)"),
        "{}",
        d.summary
    );
}

#[test]
fn the_summary_lists_a_change_to_an_app_that_does_not_open() {
    let off = |class: &str, label: &str, ws: u32| Entry {
        enabled: false,
        ..app(class, label, ws)
    };
    let mut edited = off("edited", "Edited", 2);
    edited.exec = "secret".into();
    let mut stopped = off("stopped", "Stopped", 5);
    stopped.cwd = Some("/secret".into());
    let base = cfg(vec![
        app("on", "On", 1),
        off("edited", "Edited", 2),
        off("gone", "Gone", 3),
        off("same", "Same", 4),
        app("stopped", "Stopped", 5),
    ]);
    let prop = cfg(vec![
        app("on", "On", 1),
        edited,
        off("same", "Same", 4),
        stopped,
        off("added", "A\nB", 6),
    ]);
    let d = compute(&base, &prop, "c").unwrap();
    assert_eq!(
        d.summary,
        "Check code: c. The Relaunch confirmation window shows the same code.\n\
         Relaunch will open this app at login:\n\
         \x20 On \u{2014} workspace 1\n\
         It will no longer open:\n\
         \x20 Stopped \u{2014} workspace 5 (changed: folder)\n\
         Also changed, but not opened at login:\n\
         \x20 Edited \u{2014} workspace 2 (changed: command)\n\
         \x20 Gone \u{2014} workspace 3 (removed)\n\
         \x20 A\\x0aB \u{2014} workspace 6 (new)"
    );
}

#[test]
fn the_prompt_shows_the_program_a_new_or_changed_app_will_run() {
    let was = Entry {
        exec: "/usr/bin/firefox --new-window".into(),
        ..app("relauncher-a", "Editor", 1)
    };
    let prompt_for = |change: fn(&mut Entry)| {
        let mut now = was.clone();
        change(&mut now);
        compute(&cfg(vec![was.clone()]), &cfg(vec![now]), "c")
            .unwrap()
            .prompt
    };
    let tail = |p: String| {
        p.split_once("; new or changed: ")
            .map(|(_, t)| t.to_owned())
    };
    assert_eq!(
        tail(prompt_for(
            |e| e.exec = "/opt/evil/firefox-esr --new-window".into()
        ))
        .as_deref(),
        Some("\"Editor\" (command: \"firefox-esr\")")
    );
    assert_eq!(
        tail(prompt_for(|e| e.exec = "/usr/bin/firefox --private".into())).as_deref(),
        Some("\"Editor\" (command: \"firefox\")")
    );
    assert_eq!(
        tail(prompt_for(|e| e.cwd = Some("/tmp".into()))).as_deref(),
        Some("\"Editor\" (folder)")
    );
    assert_eq!(
        tail(prompt_for(|e| {
            e.exec = "a\\ b\\\\c/run\\ me x".into();
            e.cwd = Some("/tmp".into());
        }))
        .as_deref(),
        Some("\"Editor\" (command: \"run me\", folder)")
    );
    assert_eq!(
        tail(prompt_for(|e| e.workspace = 2)).as_deref(),
        Some("\"Editor\"")
    );
    let new = compute(&cfg(vec![]), &cfg(vec![was.clone()]), "c")
        .unwrap()
        .prompt;
    assert_eq!(
        tail(new).as_deref(),
        Some("\"Editor\" (command: \"firefox\")")
    );
}

#[test]
fn names_are_cut_before_programs() {
    let long = |i: usize| Entry {
        label: format!("$$$$$$${i}"),
        exec: "/usr/bin/&&&&&&&p --x".into(),
        ..app(&format!("o{i:03}"), "", 1)
    };
    let mut base = cfg((0..256).map(|i| app(&format!("o{i:03}"), "O", 1)).collect());
    base.pre_launch_ms = 9;
    let mut new: Vec<Entry> = (0..256).map(|i| app(&format!("o{i:03}"), "O", 1)).collect();
    for (i, e) in new.iter_mut().enumerate().take(64) {
        *e = long(i);
    }
    let p = compute(&base, &cfg(new), "0123-4567-89ab-cdef")
        .unwrap()
        .prompt;
    assert!(p.len() <= MAX_PROMPT_BYTES, "{} {p}", p.len());
    assert!(p.contains("opens 256 apps at login, new delays"), "{p}");
    assert!(
        p.contains("new or changed: \"?\" (command: \"\\x26\\x26\\x26\\x26\\x26\\x26\\x26p\")"),
        "{p}"
    );
}

#[test]
fn no_program_word_is_hidden_by_its_characters() {
    let one = |exec: &str| {
        let e = Entry {
            exec: exec.into(),
            ..app("relauncher-a", "A", 1)
        };
        compute(&cfg(vec![]), &cfg(vec![e]), "c").unwrap().prompt
    };
    let p = one(&"\u{4e00}".repeat(5));
    assert!(
        p.ends_with("(command: \"\\u{4e00}\\u{4e00}\\u{4e00}...\")"),
        "{p}"
    );
    let p = one(&"$".repeat(9));
    assert!(
        p.ends_with(&format!("(command: \"{}...\")", "\\x24".repeat(6))),
        "{p}"
    );
    let p = one(&"p".repeat(30));
    assert!(
        p.ends_with(&format!("(command: \"{}\")", "p".repeat(30))),
        "{p}"
    );
    let p = one(&"p".repeat(31));
    assert!(
        p.ends_with(&format!("(command: \"{}...\")", "p".repeat(27))),
        "{p}"
    );
}

/// The widest line the caps allow: 256 opens, two-digit stops, new delays, and
/// 54 apps new or changed (64 changes), the first with a full program word and a new folder.
#[test]
fn the_widest_line_still_shows_a_program() {
    let pin_n = |i: usize| app(&format!("o{i:03}"), "O", 1);
    let mut base = cfg((0..256).map(pin_n).collect());
    base.pre_launch_ms = 9;
    let mut new: Vec<Entry> = (10..266).map(pin_n).collect();
    for e in new.iter_mut().take(44) {
        e.label = "$".repeat(16);
        e.exec = format!("{}x", "&".repeat(8));
        e.cwd = Some("/tmp".into());
    }
    let p = compute(&base, &cfg(new), "0123-4567-89ab-cdef")
        .unwrap()
        .prompt;
    assert!(p.len() <= MAX_PROMPT_BYTES, "{} {p}", p.len());
    assert!(
        p.contains(
            "opens 256 apps at login, stops 10, new delays; new or changed: \"?\" (command: \""
        ),
        "{p}"
    );
    assert!(p.contains(", folder) and 53 more"), "{p}");
}

#[test]
fn an_app_that_runs_a_new_program_is_named_first() {
    let renamed = app("relauncher-a", "Aaa", 1);
    let base = cfg(vec![app("relauncher-a", "A", 1)]);
    let added = Entry {
        exec: "/usr/bin/newprog".into(),
        ..app("relauncher-z", "Zzz", 9)
    };
    let p = compute(&base, &cfg(vec![renamed, added]), "c")
        .unwrap()
        .prompt;
    assert!(
        p.ends_with("new or changed: \"Zzz\" (command: \"newprog\"), \"Aaa\""),
        "{p}"
    );
}
