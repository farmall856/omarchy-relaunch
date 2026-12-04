//! Shell quoting, splitting and the program-word check (relaunch-shell).
#![allow(clippy::unwrap_used, reason = "test code")]

mod common;

use common::{argv_word, cases, hostile_string};
use proptest::prelude::*;
use relaunch_shell::argv::{
    basename, is_relaunch_exec, is_wrapper_cmd, leaf_for_exec, leaf_from_argv, program,
};
use relaunch_shell::execcheck::{self, plain_argv, Mode, Program};
use relaunch_shell::shell::{names_shell_syntax, quote_argv, split_ifs, split_stored, Exec};

/// What bash hands a program when it runs `printf '%s\0' <quoted argv>`.
fn bash_argv(quoted: &str) -> Vec<String> {
    let out = std::process::Command::new("/usr/bin/bash")
        .arg("-c")
        .arg(format!("printf '%s\\0' {quoted}"))
        .env_clear()
        .output()
        .unwrap();
    assert!(out.status.success(), "{quoted:?}");
    let mut words: Vec<String> = out
        .stdout
        .split(|&b| b == 0)
        .map(|w| String::from_utf8(w.to_vec()).unwrap())
        .collect();
    words.pop();
    words
}

fn has_ascii_control(w: &str) -> bool {
    w.bytes().any(|b| b < 0x20 || b == 0x7f)
}

proptest! {
    #![proptest_config(cases(64))]

    #[test]
    fn bash_reads_a_quoted_argv_back_exactly(
        argv in prop::collection::vec(argv_word(12), 1..5)
    ) {
        prop_assert_eq!(bash_argv(&quote_argv(&argv)), argv);
    }
}

proptest! {
    #![proptest_config(cases(256))]

    #[test]
    fn a_quoted_argv_is_plain_words(
        argv in prop::collection::vec(argv_word(12), 1..6)
    ) {
        let first = argv.first().unwrap();
        prop_assume!(!names_shell_syntax(first));
        prop_assert_eq!(plain_argv(&quote_argv(&argv)), Some(argv));
    }

    #[test]
    fn the_stored_split_undoes_quoting_without_control_characters(
        argv in prop::collection::vec(
            argv_word(12).prop_map(|w| w.chars().filter(|c| !has_ascii_control(&c.to_string())).collect::<String>()),
            1..6,
        )
    ) {
        prop_assert_eq!(split_stored(&quote_argv(&argv)), argv);
    }

    #[test]
    fn the_program_of_exec_from_argv_is_its_first_word(
        argv in prop::collection::vec(argv_word(12), 1..6)
    ) {
        let first = argv.first().unwrap().clone();
        prop_assume!(!first.is_empty() && !first.starts_with('-') && !is_wrapper_cmd(&first));
        let mode = if names_shell_syntax(&first) { Mode::Direct } else { Mode::Shell };
        let exec = Exec::from_argv(&argv).into_string();
        prop_assert_eq!(execcheck::program(&exec), Program::Word(first, mode));
    }

    #[test]
    fn any_command_text_is_judged_without_panicking(s in hostile_string(80)) {
        let _ = split_stored(&s);
        let _ = split_ifs(&s);
        let _ = plain_argv(&s);
        let _ = execcheck::program(&s);
        let _ = leaf_for_exec(&s);
        let _ = is_relaunch_exec(&s);
        let _ = basename(&s);
        // A PATH of directories that do not exist: only the parse is exercised.
        let path = "/nonexistent-relaunch-proptest/a:/nonexistent-relaunch-proptest/b";
        let _ = execcheck::exec_is_ok(&s, path);
        let _ = execcheck::exec_is_ok_in(&s, path, Mode::Direct);
    }

    #[test]
    fn any_argv_is_judged_without_panicking(
        argv in prop::collection::vec(hostile_string(12), 0..6)
    ) {
        let _ = program(&argv);
        let _ = leaf_from_argv(&argv);
        let _ = quote_argv(&argv);
    }

    #[test]
    fn split_ifs_words_are_never_empty_and_hold_no_separator(s in hostile_string(80)) {
        for w in split_ifs(&s) {
            prop_assert!(!w.is_empty());
            prop_assert!(!w.contains([' ', '\t', '\n']));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Boot runs a stored command with `bash -c`: a first word shaped like an
    /// assignment is still the program, never a prefix to the next word.
    #[test]
    fn bash_runs_the_first_word_even_when_it_looks_like_an_assignment(
        first in "[A-Za-z_][A-Za-z0-9_]{0,4}=[ -~]{0,8}",
    ) {
        let argv = [first.as_str(), "printf", "%s", "ran-the-second-word"];
        let exec = Exec::from_argv(&argv).into_string();
        let out = std::process::Command::new("/usr/bin/bash")
            .arg("-c")
            .arg(&exec)
            .env_clear()
            .env("PATH", "/usr/bin")
            .output()
            .unwrap();
        prop_assert_ne!(
            String::from_utf8_lossy(&out.stdout),
            "ran-the-second-word",
            "{:?} ran argv[1], not argv[0]", exec
        );
    }
}

#[test]
fn exec_from_argv_runs_a_program_named_like_an_assignment() {
    let argv = ["a=/x", "printf", "%s", "ran-the-second-word"];
    let exec = Exec::from_argv(&argv).into_string();
    let out = std::process::Command::new("/usr/bin/bash")
        .arg("-c")
        .arg(&exec)
        .env_clear()
        .env("PATH", "/usr/bin")
        .output()
        .unwrap();
    assert_ne!(
        String::from_utf8_lossy(&out.stdout),
        "ran-the-second-word",
        "{exec:?} ran argv[1], not argv[0]"
    );
}
