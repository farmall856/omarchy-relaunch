//! The one printable-ASCII form of a signed value that review surfaces show.

use std::fmt::Write as _;

/// `s` in printable ASCII, the form the panel's Details and root's full
/// view both show a signed value in: backslash, quote, every control and
/// every non-ASCII character become `\\`, `\x22`, `\xNN` or `\u{...}`, so
/// two different values never look alike.
#[must_use]
pub fn ascii_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let cp = u32::from(c);
        match c {
            '\\' => out.push_str("\\\\"),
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

#[cfg(test)]
mod tests {
    use super::ascii_escape;

    #[test]
    fn printable_ascii_stays_and_everything_else_is_spelled_out() {
        assert_eq!(ascii_escape("ab ~Z"), "ab ~Z");
        assert_eq!(ascii_escape("a\\b\"c"), "a\\\\b\\x22c");
        assert_eq!(ascii_escape("\u{1b}\u{7f}\u{ff}"), "\\x1b\\x7f\\xff");
        assert_eq!(
            ascii_escape("\u{100}\u{202e}\u{1f600}"),
            "\\u{0100}\\u{202e}\\u{1f600}"
        );
        assert_eq!(ascii_escape(""), "");
    }
}
