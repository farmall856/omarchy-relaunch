//! One formatter for a launch's command and folder: the panel's edit field
//! (the engine's `execText`/`cwdText`) and root's authorize-changes list show
//! the same characters, the text is printable, and editable text reads back to
//! the same signed `exec` and, run by bash, to the same argv.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]

mod common;

use common::{argv_word, cases, hostile_string};
use proptest::prelude::*;
use relaunch_core::{Entry, ExecSource, Launcher, Provenance, SignedConfig};
use relaunch_desktop::{canonical_exec_string, split_canonical_exec};
use relaunch_shell::display::{command_text, exec_from_text, folder_text, is_hidden, SHELL};
use relaunchctl::confirm::{render, Shown};

fn config(exec: &str, cwd: Option<String>) -> SignedConfig {
    SignedConfig {
        v: 2,
        uid: 1000,
        user: "laytonf".into(),
        gen: 2,
        pre_launch_ms: 0,
        post_launch_ms: 0,
        entries: vec![Entry {
            class: "relauncher-0000000000000001".into(),
            window_class: "w".into(),
            workspace: 1,
            float: None,
            label: "L".into(),
            exec: exec.into(),
            exec_source: ExecSource::OverridesTable,
            provenance: Provenance::None,
            launcher: Launcher {
                path: "/l".into(),
                sha256: "ab".repeat(32),
            },
            cwd,
            enabled: true,
        }],
    }
}

/// The text after `label` on root's list.
fn root_line(lines: &[String], label: &str) -> String {
    lines
        .iter()
        .find_map(|l| l.strip_prefix(label))
        .unwrap()
        .to_string()
}

/// What bash runs for a command line: `printf '%s\0'` of its words.
fn bash_words(text: &str) -> Vec<String> {
    let out = std::process::Command::new("/usr/bin/bash")
        .arg("-c")
        .arg(format!("printf '%s\\0' {text}"))
        .env_clear()
        // `\u` escapes need a UTF-8 locale, as in the user's terminal.
        .env("LC_ALL", "C.UTF-8")
        .output()
        .unwrap();
    assert!(out.status.success(), "{text:?}");
    let mut w: Vec<String> = out
        .stdout
        .split(|&b| b == 0)
        .map(|w| String::from_utf8(w.to_vec()).unwrap())
        .collect();
    w.pop();
    w
}

fn argv_or_typed() -> impl Strategy<Value = Vec<String>> {
    prop_oneof![
        prop::collection::vec(argv_word(12), 1..5),
        hostile_string(20).prop_map(|t| vec![
            SHELL.to_string(),
            "-c".to_string(),
            t.replace('\0', "")
        ]),
    ]
}

proptest! {
    #![proptest_config(cases(256))]

    #[test]
    fn the_panel_and_root_show_the_same_command_and_folder(
        argv in argv_or_typed(),
        cwd in prop::option::of(argv_word(16)),
    ) {
        let exec = canonical_exec_string(&argv);
        // The panel's field text: the engine's execText, shown verbatim.
        let panel = relaunch_engine::edit::exec_text(&exec);
        let panel_folder = folder_text(cwd.as_deref());
        // New: the command and folder lines. Changed (from a different
        // command and folder): the `now` lines.
        let mut none = config("", None);
        none.entries.clear();
        let new = Shown { proposal: config(&exec, cwd.clone()), base: none };
        let changed = Shown {
            proposal: config(&exec, cwd.clone()),
            base: config("other\\ command", Some("/elsewhere".into())),
        };
        let now = "                now  ";
        for full in [false, true] {
            let lines: Vec<String> = render(&new, full).into_iter().map(|l| l.text).collect();
            prop_assert_eq!(root_line(&lines, "    command     "), panel.clone());
            prop_assert_eq!(root_line(&lines, "    folder      "), panel_folder.clone());
            let lines: Vec<String> = render(&changed, full).into_iter().map(|l| l.text).collect();
            let at = lines.iter().position(|l| l.starts_with("    command     was  ")).unwrap();
            prop_assert_eq!(lines[at + 1].strip_prefix(now), Some(panel.as_str()));
            if cwd.is_some() {
                let at = lines.iter().position(|l| l.starts_with("    folder      was  ")).unwrap();
                prop_assert_eq!(lines[at + 1].strip_prefix(now), Some(panel_folder.as_str()));
            }
        }
        prop_assert!(!panel.chars().any(is_hidden), "{:?}", panel);
        prop_assert!(!panel_folder.chars().any(is_hidden), "{:?}", panel_folder);
    }

    #[test]
    fn editable_text_saves_back_to_the_same_exec(argv in argv_or_typed()) {
        let exec = canonical_exec_string(&argv);
        let t = command_text(&exec);
        if t.editable {
            prop_assert_eq!(exec_from_text(&t.text), exec);
        }
    }
}

proptest! {
    #![proptest_config(cases(64))]

    /// An argv shown as words is what bash runs for that text.
    #[test]
    fn bash_reads_shown_words_back_to_the_argv(argv in prop::collection::vec(argv_word(10), 1..4)) {
        let exec = canonical_exec_string(&argv);
        let t = command_text(&exec);
        prop_assume!(split_canonical_exec(&exec) == argv);
        prop_assume!(!(argv.len() == 3 && argv[0] == SHELL && argv[1] == "-c"));
        prop_assert_eq!(bash_words(&t.text), argv);
    }
}
