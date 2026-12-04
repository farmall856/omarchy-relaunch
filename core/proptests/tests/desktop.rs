//! `.desktop` and `Exec` parsing (relaunch-desktop).
#![allow(clippy::unwrap_used, reason = "test code")]

mod common;

use common::{argv_word, cases, desktop_value, hostile_string, launcher_text};
use proptest::prelude::*;
use relaunch_desktop::{
    canonical_exec, canonical_exec_string, index_keys, parse_entry, parse_exec,
    split_canonical_exec,
};

/// One piece of an `Exec` argument: literal text, `%%`, or a field code.
#[derive(Debug, Clone)]
enum Seg {
    Lit(String),
    Percent,
    Dropped(char),
}

fn seg() -> impl Strategy<Value = Seg> {
    prop_oneof![
        3 => argv_word(6).prop_map(|s| Seg::Lit(s.replace('%', ""))),
        1 => Just(Seg::Percent),
        1 => prop::sample::select(vec!['f', 'F', 'u', 'U', 'd', 'D', 'n', 'N', 'v', 'm'])
            .prop_map(Seg::Dropped),
    ]
}

/// One argument written in the quoted `Exec` form.
fn render(arg: &[Seg]) -> String {
    let mut q = String::from("\"");
    for s in arg {
        match s {
            Seg::Lit(t) => {
                for c in t.chars() {
                    if matches!(c, '"' | '`' | '$' | '\\') {
                        q.push('\\');
                    }
                    q.push(c);
                }
            }
            Seg::Percent => q.push_str("%%"),
            Seg::Dropped(c) => {
                q.push('%');
                q.push(*c);
            }
        }
    }
    q.push('"');
    q
}

/// What the argument becomes: `None` when it was only field codes.
fn expected(arg: &[Seg]) -> Option<String> {
    let mut out = String::new();
    let mut had_code = false;
    for s in arg {
        match s {
            Seg::Lit(t) => out.push_str(t),
            Seg::Percent => out.push('%'),
            Seg::Dropped(_) => had_code = true,
        }
    }
    (!(out.is_empty() && had_code)).then_some(out)
}

fn entry_with_exec(exec_value: &str) -> String {
    format!("[Desktop Entry]\nType=Application\nName=x\nExec={exec_value}\n")
}

proptest! {
    #![proptest_config(cases(256))]

    #[test]
    fn any_buffer_is_parsed_or_refused_without_panicking(buf in hostile_string(200)) {
        let _ = parse_entry(&buf);
        let _ = canonical_exec(&buf);
        let _ = index_keys(&buf);
    }

    #[test]
    fn any_exec_line_is_parsed_or_refused_without_panicking(exec in hostile_string(80)) {
        let buf = entry_with_exec(&exec);
        let _ = parse_entry(&buf);
        let _ = canonical_exec(&buf);
    }

    #[test]
    fn the_canonical_exec_splits_back_to_its_argv(
        argv in prop::collection::vec(argv_word(12), 1..8)
    ) {
        prop_assert_eq!(split_canonical_exec(&canonical_exec_string(&argv)), argv);
    }

    #[test]
    fn distinct_argvs_never_share_a_canonical_exec(
        a in prop::collection::vec(argv_word(4), 1..4),
        b in prop::collection::vec(argv_word(4), 1..4),
    ) {
        if a != b {
            prop_assert_ne!(canonical_exec_string(&a), canonical_exec_string(&b));
        }
    }

    #[test]
    fn a_quoted_exec_parses_back_to_its_argv(
        argv in prop::collection::vec(argv_word(16), 1..6)
    ) {
        let buf = launcher_text(&argv, None);
        prop_assert_eq!(parse_exec(&buf).unwrap(), argv);
    }

    #[test]
    fn field_codes_expand_as_the_spec_says(
        args in prop::collection::vec(prop::collection::vec(seg(), 0..4), 1..5)
    ) {
        let exec = args.iter().map(|a| render(a)).collect::<Vec<_>>().join(" ");
        let want: Vec<String> = args.iter().filter_map(|a| expected(a)).collect();
        let got = parse_exec(&entry_with_exec(&desktop_value(&exec)));
        if want.is_empty() {
            prop_assert!(got.is_err(), "{:?}", got);
        } else {
            prop_assert_eq!(got.unwrap(), want);
        }
    }

    #[test]
    fn an_informational_or_unknown_field_code_is_refused(
        before in argv_word(6),
        code in any::<char>(),
    ) {
        prop_assume!(!matches!(code, '%' | 'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm'));
        prop_assume!(!matches!(code, '"' | '`' | '$' | '\\' | '\0'));
        let lit = render(&[Seg::Lit(before.replace('%', ""))]);
        // Put the code inside the same quoted word.
        let exec = format!("{}%{code}\"", lit.trim_end_matches('"'));
        prop_assert!(parse_exec(&entry_with_exec(&desktop_value(&exec))).is_err());
    }
}

// relaunch-desktop documents that a canonical exec "carries no control
// characters". It does when the launcher's Exec has one: ["\u{7f}"] shrinks
// out of this property (seed in desktop.proptest-regressions). Ignored until
// that is decided; run with --ignored to see it.
proptest! {
    #![proptest_config(cases(256))]

    #[test]
    #[ignore = "B5 in docs/bug-inventory.md: a canonical exec can carry a control character"]
    fn a_launcher_canonical_exec_has_no_control_characters(
        argv in prop::collection::vec(argv_word(12), 1..5)
    ) {
        if let Ok(c) = canonical_exec(&launcher_text(&argv, None)) {
            prop_assert!(!c.chars().any(char::is_control), "{:?}", c);
        }
    }
}
