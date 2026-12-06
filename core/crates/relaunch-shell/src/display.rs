//! The one way a launch's command and folder are written for people: the
//! panel's edit field and root's authorize-changes list both show exactly
//! this text. It is printable (control, format and bidi characters are
//! written as bash escapes), and when it is editable, `set-exec` reads it back
//! to the same signed `exec`.

use crate::execcheck::plain_argv;
use crate::shell::{is_bash_assignment, quote_word};
use relaunch_desktop::{canonical_exec_string, split_canonical_exec};
use std::fmt::Write as _;

/// The shell `set-exec` wraps a typed command in, by absolute path, so
/// nothing earlier on `PATH` can stand in for it.
pub const SHELL: &str = "/usr/bin/bash";

/// A launch command as people see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandText {
    /// The text shown, character for character, on every surface.
    pub text: String,
    /// Whether saving `text` unchanged gives back the same signed `exec`.
    /// When false the panel shows it read-only.
    pub editable: bool,
}

/// A character that would move the cursor, recolour, or hide or reorder text.
#[must_use]
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// One word, quoted as bash reads it back, never holding a hidden character.
#[must_use]
pub fn display_word(word: &str) -> String {
    if !word.chars().any(is_hidden) {
        return quote_word(word);
    }
    let mut out = String::from("$'");
    for c in word.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\x1b' => out.push_str("\\E"),
            c if is_hidden(c) && (c as u32) < 0x80 => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c if is_hidden(c) && (c as u32) <= 0xffff => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if is_hidden(c) => {
                let _ = write!(out, "\\U{:08x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn display_argv(argv: &[String]) -> String {
    let words = argv
        .iter()
        .map(|w| display_word(w))
        .collect::<Vec<_>>()
        .join(" ");
    match words.find('=') {
        Some(at) if is_bash_assignment(&words) => format!("{}\\{}", &words[..at], &words[at..]),
        _ => words,
    }
}

/// What `set-exec` stores for typed `text`.
#[must_use]
pub fn exec_from_text(text: &str) -> String {
    let argv = plain_argv(text)
        .unwrap_or_else(|| vec![SHELL.to_owned(), "-c".to_owned(), text.to_owned()]);
    canonical_exec_string(&argv)
}

/// A signed `exec` as people see and edit it: a typed `bash -c TEXT` is
/// TEXT when that reads back the same, any other argv its words, quoted.
#[must_use]
pub fn command_text(exec: &str) -> CommandText {
    let argv = split_canonical_exec(exec);
    let typed = match argv.as_slice() {
        [shell, flag, text] if shell == SHELL && flag == "-c" && !text.chars().any(is_hidden) => {
            Some(text.clone())
        }
        _ => None,
    };
    let text = typed
        .filter(|t| exec_from_text(t) == exec)
        .unwrap_or_else(|| display_argv(&argv));
    let editable = exec_from_text(&text) == exec;
    CommandText { text, editable }
}

/// A launch's working folder as people see it; `None` is the home folder.
#[must_use]
pub fn folder_text(cwd: Option<&str>) -> String {
    cwd.map_or_else(|| "(home folder)".to_owned(), display_word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_commands_read_as_typed() {
        let exec = canonical_exec_string(&["firefox".into(), "--new-window".into()]);
        assert_eq!(
            command_text(&exec),
            CommandText {
                text: "firefox --new-window".into(),
                editable: true
            }
        );
        let shell = canonical_exec_string(&[SHELL.into(), "-c".into(), "a | b".into()]);
        assert_eq!(command_text(&shell).text, "a | b");
    }

    fn argv_text(argv: &[&str]) -> CommandText {
        command_text(&canonical_exec_string(
            &argv.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>(),
        ))
    }

    #[test]
    fn each_kind_of_hidden_character_has_its_escape() {
        assert_eq!(argv_text(&["p", "\u{1}"]).text, "p $'\\x01'");
        assert_eq!(argv_text(&["p", "\u{7f}"]).text, "p $'\\x7f'");
        assert_eq!(argv_text(&["p", "\u{85}"]).text, "p $'\\u0085'");
        assert_eq!(argv_text(&["p", "\u{80}"]).text, "p $'\\u0080'");
        assert_eq!(argv_text(&["p", "\u{e0001}"]).text, "p $'\\U000e0001'");
        assert_eq!(
            argv_text(&["p", "a'\\\t\r\n"]).text,
            "p $'a\\'\\\\\\t\\r\\n'"
        );
        for w in ["\u{1}", "\u{7f}", "\u{85}", "\u{e0001}", "a'\\\t\r\n"] {
            assert!(argv_text(&["p", w]).editable, "{w:?}");
        }
    }

    #[test]
    fn a_typed_command_with_hidden_characters_is_shown_as_its_argv() {
        let t = argv_text(&[SHELL, "-c", "echo \u{1b}[2J"]);
        assert_eq!(t.text, "/usr/bin/bash -c $'echo \\E[2J'");
        assert!(t.editable);
    }

    #[test]
    fn only_a_leading_assignment_has_its_equals_escaped() {
        assert_eq!(argv_text(&["a=/x", "printf"]).text, "a\\=/x printf");
        assert!(argv_text(&["a=/x", "printf"]).editable);
        assert_eq!(argv_text(&["prog", "a=b"]).text, "prog a=b");
    }

    #[test]
    fn the_folder_is_the_home_folder_or_the_path_as_a_word() {
        assert_eq!(folder_text(None), "(home folder)");
        assert_eq!(folder_text(Some("/srv/a b")), quote_word("/srv/a b"));
        assert_eq!(folder_text(Some("/x\u{1b}")), "$'/x\\E'");
    }

    #[test]
    fn hidden_characters_are_written_as_escapes() {
        let exec = canonical_exec_string(&["prog".into(), "a\u{1b}[2Kb\u{202e}c".into()]);
        let t = command_text(&exec);
        assert_eq!(t.text, "prog $'a\\E[2Kb\\u202ec'");
        assert!(!t.text.chars().any(is_hidden));
        assert!(t.editable);
    }
}
