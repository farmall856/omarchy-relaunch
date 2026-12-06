//! The authorize-changes confirm screen, apart from the terminal: the keys,
//! the Yes/No choice, scrolling, and each frame with relaunchd's countdown.

use std::time::Duration;

/// How the review ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Sign the list that was shown.
    Yes,
    /// Sign nothing.
    No,
    /// relaunchd's deadline passed (or the change ended): sign nothing.
    Expired,
}

/// A key the screen understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// `y`: select Yes; Enter then submits it.
    Yes,
    /// `n`: answer No at once.
    No,
    /// Tab: the other choice.
    Toggle,
    /// Left arrow or `h`: select Yes.
    Left,
    /// Right arrow or `l`: select No.
    Right,
    /// Enter: submit the selection.
    Enter,
    /// Up arrow or `k`.
    Up,
    /// Down arrow or `j`.
    Down,
    /// Page Up.
    PageUp,
    /// Page Down or space.
    PageDown,
    /// Esc, Ctrl-C or `q`: answer No.
    Cancel,
    /// `d`: switch between the summary and everything that is signed.
    Detail,
}

/// The keys in bytes read from a raw terminal. A lone Esc is Cancel. Every
/// escape sequence is read to its end (CSI and SS3 to their final byte; OSC,
/// DCS, APC, PM and SOS to BEL or ST) and only the plain arrows, Shift-Tab and
/// Page Up/Down mean anything, so no byte of a longer sequence (a modified
/// arrow, a function key, a mouse report, a terminal's reply) is read as a key.
/// Esc and another key (Alt and that key) is ignored.
#[must_use]
pub fn keys(bytes: &[u8]) -> Vec<Key> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        i += 1;
        let key = match b {
            b'y' | b'Y' => Some(Key::Yes),
            b'n' | b'N' => Some(Key::No),
            b'\t' => Some(Key::Toggle),
            b'\r' | b'\n' => Some(Key::Enter),
            b'h' => Some(Key::Left),
            b'l' => Some(Key::Right),
            b'k' => Some(Key::Up),
            b'j' => Some(Key::Down),
            b' ' => Some(Key::PageDown),
            b'q' | 3 => Some(Key::Cancel),
            b'd' => Some(Key::Detail),
            0x1b => {
                let (key, used) = escape_sequence(bytes.get(i..).unwrap_or_default());
                i += used;
                key
            }
            _ => None,
        };
        out.extend(key);
    }
    out
}

/// The key of the escape sequence whose bytes after Esc are `rest`, and how
/// many of them it takes.
fn escape_sequence(rest: &[u8]) -> (Option<Key>, usize) {
    let (key, used, _) = escape_sequence_ends(rest);
    (key, used)
}

/// [`escape_sequence`], and whether the sequence ended within `rest` (a lone
/// Esc at the end has not: more of it may still be on its way).
fn escape_sequence_ends(rest: &[u8]) -> (Option<Key>, usize, bool) {
    let Some(&kind) = rest.first() else {
        return (Some(Key::Cancel), 0, false);
    };
    match kind {
        b'[' | b'O' => {
            let params = rest
                .iter()
                .skip(1)
                .take_while(|c| (0x20..=0x3f).contains(*c))
                .count();
            let fin = rest
                .get(1 + params)
                .copied()
                .filter(|c| (0x40..=0x7e).contains(c));
            let used = 1 + params + usize::from(fin.is_some());
            let key = match (rest.get(1..=params).unwrap_or_default(), fin) {
                (b"", Some(b'A')) => Some(Key::Up),
                (b"", Some(b'B')) => Some(Key::Down),
                (b"", Some(b'C')) => Some(Key::Right),
                (b"", Some(b'D')) => Some(Key::Left),
                (b"", Some(b'Z')) => Some(Key::Toggle),
                (b"5", Some(b'~')) if kind == b'[' => Some(Key::PageUp),
                (b"6", Some(b'~')) if kind == b'[' => Some(Key::PageDown),
                _ => None,
            };
            (key, used, fin.is_some() || rest.len() > 1 + params)
        }
        b']' | b'P' | b'_' | b'^' | b'X' => {
            let mut used = 1;
            while let Some(&c) = rest.get(used) {
                used += 1;
                if c == 7 {
                    return (None, used, true);
                }
                if c == 0x1b && rest.get(used) == Some(&b'\\') {
                    used += 1;
                    return (None, used, true);
                }
            }
            (None, used, false)
        }
        _ => (None, 1, true),
    }
}

/// How many leading bytes of `bytes` hold only whole keys: the rest is an
/// escape sequence (or a lone Esc) that the next read may finish.
#[must_use]
pub fn whole_keys(bytes: &[u8]) -> usize {
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == 0x1b {
            let (_, used, ended) = escape_sequence_ends(bytes.get(i + 1..).unwrap_or_default());
            if !ended {
                return i;
            }
            i += used;
        }
        i += 1;
    }
    i
}

/// Idle ticks with nothing typed before a key counts: typing that was under
/// way when the list appeared (the rest of a password once a fingerprint was
/// accepted, say) is dropped until the person stops and reads.
pub const QUIET_TICKS: u32 = 4;

/// The time left as `m:ss`, rounded up, so it reads 0:00 only at the end.
#[must_use]
pub fn clock(left: Duration) -> String {
    let secs = left.as_millis().div_ceil(1000);
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// What relaunchd's deadline means for the screen: `left` is the time
/// relaunchd reports for the change shown, `None` once it no longer waits
/// for that change.
#[must_use]
pub fn expired(left: Option<Duration>) -> bool {
    left.is_none_or(|d| d.is_zero())
}

/// What the terminal gave in one wait for input.
pub enum Input {
    /// Bytes typed.
    Bytes(Vec<u8>),
    /// Nothing before the next tick.
    Idle,
    /// The terminal is gone.
    Closed,
    /// The terminal is now this many columns and rows.
    Resize(usize, usize),
}

/// Run the screen until an answer. Each round reads the time left from
/// relaunchd (`left`, the one deadline; there is no local timer), ends as
/// [`Answer::Expired`] when relaunchd no longer waits, draws, then waits one
/// tick for input. Nothing typed counts until [`QUIET_TICKS`] idle ticks
/// have passed with nothing typed; an escape sequence split between two reads
/// is read whole, and one still unfinished at an idle tick is read as it is.
pub fn run(
    screen: &mut Screen,
    mut left: impl FnMut() -> Option<Duration>,
    mut input: impl FnMut() -> Input,
    mut draw: impl FnMut(&[String]),
) -> Answer {
    let mut quiet = 0;
    let mut pending: Vec<u8> = Vec::new();
    loop {
        let now = left();
        let Some(time) = now.filter(|_| !expired(now)) else {
            return Answer::Expired;
        };
        draw(&screen.frame(time));
        match input() {
            Input::Bytes(_) if quiet < QUIET_TICKS => {
                quiet = 0;
                pending.clear();
            }
            Input::Bytes(b) => {
                pending.extend(b);
                let whole = whole_keys(&pending);
                let rest = pending.split_off(whole);
                if let Some(a) = keys(&pending).into_iter().find_map(|k| screen.key(k)) {
                    return a;
                }
                pending = rest;
            }
            Input::Idle => {
                quiet = quiet.saturating_add(1);
                let left_over = std::mem::take(&mut pending);
                if let Some(a) = keys(&left_over).into_iter().find_map(|k| screen.key(k)) {
                    return a;
                }
            }
            Input::Resize(width, height) => screen.resize(width, height),
            Input::Closed => return Answer::No,
        }
    }
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Ordinary text.
    Plain,
    /// The title bar.
    Title,
    /// A section heading.
    Section,
    /// A new app (green).
    New,
    /// A changed app (yellow).
    Changed,
    /// A removed app (red).
    Removed,
    /// An unchanged app (dim).
    Dim,
}

impl Style {
    fn sgr(self) -> &'static str {
        match self {
            Style::Plain => "",
            Style::Title => "\x1b[1;7m",
            Style::Section => "\x1b[1m",
            Style::New => "\x1b[1;32m",
            Style::Changed => "\x1b[1;33m",
            Style::Removed => "\x1b[1;31m",
            Style::Dim => "\x1b[2m",
        }
    }
}

/// One logical line: its text (already escaped), how it is drawn, and the
/// column its wrapped rows start at, so a value stays under its column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// How it is drawn.
    pub style: Style,
    /// Where continuation rows start.
    pub hang: usize,
    /// The text.
    pub text: String,
}

impl Line {
    /// A line that wraps to the left edge.
    #[must_use]
    pub fn new(style: Style, text: String) -> Self {
        Line {
            style,
            hang: 0,
            text,
        }
    }

    /// A line whose wrapped rows start at column `hang`.
    #[must_use]
    pub fn hanging(style: Style, hang: usize, text: String) -> Self {
        Line { style, hang, text }
    }
}

/// The two views of one document: the default, and every signed field in
/// full (the `d` key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Views {
    /// The default view.
    pub normal: Vec<Line>,
    /// Everything that is signed.
    pub detail: Vec<Line>,
}

/// Terminal cells `c` may take: one for ASCII, and two for anything else,
/// which is the most any character takes. Overcounting only wraps sooner;
/// undercounting would push text past the edge, where it is not seen.
#[must_use]
pub fn cells(c: char) -> usize {
    if c.is_ascii() {
        1
    } else {
        2
    }
}

/// How many of `chars` fit in `width` cells; always at least one.
fn fitting(chars: &[char], width: usize) -> usize {
    let mut used = 0;
    let mut n = 0;
    for &c in chars {
        used += cells(c);
        if used > width && n > 0 {
            break;
        }
        n += 1;
    }
    n
}

/// `lines` cut to rows of at most `width` cells (see [`cells`]);
/// continuation rows are indented by each line's hang (at most half the
/// width).
#[must_use]
pub fn wrap(lines: &[Line], width: usize) -> Vec<(Style, String)> {
    let mut rows = Vec::new();
    for l in lines {
        let chars: Vec<char> = l.text.chars().collect();
        let hang = l.hang.min(width / 2);
        let (first, mut rest) = chars.split_at(fitting(&chars, width));
        rows.push((l.style, first.iter().collect()));
        while !rest.is_empty() {
            let (row, more) = rest.split_at(fitting(rest, width - hang));
            rows.push((l.style, " ".repeat(hang) + &row.iter().collect::<String>()));
            rest = more;
        }
    }
    rows
}

/// `s` cut to `width` characters (the footer is ASCII).
fn fit(s: &str, width: usize) -> String {
    s.chars().take(width).collect()
}

/// The screen's state.
pub struct Screen {
    views: Views,
    normal: Vec<(Style, String)>,
    detail: Vec<(Style, String)>,
    full: bool,
    width: usize,
    body: usize,
    top: usize,
    yes: bool,
}

/// Rows under the list: the scroll position, the keys, the question with
/// the countdown, and the choice.
const FOOTER: usize = 4;

/// Narrowest layout: a row always has room for a two-cell character after
/// its hang.
const MIN_WIDTH: usize = 4;

/// The keys, on the screen; `d` first, so a narrow terminal still shows it.
pub const HELP: &str =
    "d shows everything signed  y/Tab select  Enter submit  n/q/Esc No  PgUp/PgDn";

impl Screen {
    /// A screen for `views`, `width` x `height` characters, the default view,
    /// No selected.
    #[must_use]
    pub fn new(views: &Views, width: usize, height: usize) -> Self {
        let mut s = Screen {
            views: views.clone(),
            normal: Vec::new(),
            detail: Vec::new(),
            full: false,
            width: 0,
            body: 0,
            top: 0,
            yes: false,
        };
        s.resize(width, height);
        s
    }

    /// Lay the views out again for a terminal `width` x `height`, keeping
    /// the view, the choice and, as far as it still goes, the scroll.
    pub fn resize(&mut self, width: usize, height: usize) {
        let width = width.max(MIN_WIDTH);
        self.normal = wrap(&self.views.normal, width);
        self.detail = wrap(&self.views.detail, width);
        self.width = width;
        self.body = height.saturating_sub(FOOTER).max(1);
        self.top = self.top.min(self.last_top());
    }

    fn rows(&self) -> &[(Style, String)] {
        if self.full {
            &self.detail
        } else {
            &self.normal
        }
    }

    fn last_top(&self) -> usize {
        self.rows().len().saturating_sub(self.body)
    }

    /// Apply a key; the answer if it ends the review.
    pub fn key(&mut self, key: Key) -> Option<Answer> {
        match key {
            Key::No | Key::Cancel => return Some(Answer::No),
            Key::Enter => return Some(if self.yes { Answer::Yes } else { Answer::No }),
            Key::Toggle => self.yes = !self.yes,
            Key::Yes | Key::Left => self.yes = true,
            Key::Right => self.yes = false,
            Key::Detail => {
                self.full = !self.full;
                self.top = self.top.min(self.last_top());
            }
            Key::Up => self.top = self.top.saturating_sub(1),
            Key::Down => self.top = (self.top + 1).min(self.last_top()),
            Key::PageUp => self.top = self.top.saturating_sub(self.body),
            Key::PageDown => self.top = (self.top + self.body).min(self.last_top()),
        }
        None
    }

    /// The rows to draw, with `left` on relaunchd's clock.
    #[must_use]
    pub fn frame(&self, left: Duration) -> Vec<String> {
        let rows = self.rows();
        let end = (self.top + self.body).min(rows.len());
        let mut out: Vec<String> = rows
            .get(self.top..end)
            .unwrap_or_default()
            .iter()
            .map(|(style, text)| match style.sgr() {
                "" => text.clone(),
                sgr => format!("{sgr}{text}\x1b[0m"),
            })
            .collect();
        out.resize(self.body, String::new());
        let view = if self.full {
            "everything signed"
        } else {
            "summary"
        };
        out.push(fit(
            &format!(
                "-- lines {}-{} of {} ({view} view) --",
                self.top + 1,
                end,
                rows.len()
            ),
            self.width,
        ));
        out.push(format!("\x1b[2m{}\x1b[0m", fit(HELP, self.width)));
        out.push(fit(
            &format!(
                "Confirm changes?  Time left: {}  (then nothing is signed)",
                clock(left)
            ),
            self.width,
        ));
        let button = |label: &str, on: bool| {
            if on {
                format!("\x1b[7m {label} \x1b[0m")
            } else {
                format!(" {label} ")
            }
        };
        out.push(format!(
            "  {}   {}",
            button("Yes", self.yes),
            button("No", !self.yes)
        ));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` plain lines; the full view says "full" instead of "line".
    fn lines(n: usize) -> Views {
        let view = |word: &str| {
            (1..=n)
                .map(|i| Line::new(Style::Plain, format!("{word} {i}")))
                .collect()
        };
        Views {
            normal: view("line"),
            detail: view("full"),
        }
    }

    fn plain(s: &str) -> String {
        s.replace("\x1b[7m", "[").replace("\x1b[0m", "]")
    }

    fn answer(bytes: &[u8]) -> Option<Answer> {
        let mut s = Screen::new(&lines(3), 80, 24);
        keys(bytes).into_iter().find_map(|k| s.key(k))
    }

    #[test]
    fn y_only_selects_yes_and_n_answers_no_at_once() {
        assert_eq!(answer(b"y"), None);
        assert_eq!(answer(b"Y"), None);
        assert_eq!(answer(b"y\r"), Some(Answer::Yes));
        assert_eq!(answer(b"yl\r"), Some(Answer::No));
        assert_eq!(answer(b"n"), Some(Answer::No));
        assert_eq!(answer(b"yn"), Some(Answer::No));
        assert_eq!(answer(b"\t\x1b[Cn"), Some(Answer::No));
    }

    #[test]
    fn enter_submits_the_selection_and_no_is_the_default() {
        assert_eq!(answer(b"\r"), Some(Answer::No));
        assert_eq!(answer(b"\x1b[D\r"), Some(Answer::Yes));
        assert_eq!(answer(b"h\r"), Some(Answer::Yes));
        assert_eq!(answer(b"\t\r"), Some(Answer::Yes));
        assert_eq!(answer(b"\t\t\r"), Some(Answer::No));
        assert_eq!(answer(b"\x1b[D\x1b[C\r"), Some(Answer::No));
        assert_eq!(answer(b"\x1b[D\x1b[Z\r"), Some(Answer::No));
    }

    #[test]
    fn esc_ctrl_c_and_q_cancel_and_scrolling_answers_nothing() {
        assert_eq!(answer(b"\x1b"), Some(Answer::No));
        assert_eq!(answer(&[3]), Some(Answer::No));
        assert_eq!(answer(b"q"), Some(Answer::No));
        assert_eq!(answer(b"\x1b[A\x1b[B\x1b[5~\x1b[6~ jkx"), None);
    }

    #[test]
    fn each_key_is_read_from_its_bytes() {
        use Key::{Down, Enter, Left, PageDown, PageUp, Right, Toggle, Up};
        assert_eq!(keys(b"jk l h"), [Down, Up, PageDown, Right, PageDown, Left]);
        assert_eq!(
            keys(b"\x1b[A\x1b[B\x1b[C\x1b[D\x1bOA\x1b[Z"),
            [Up, Down, Right, Left, Up, Toggle]
        );
        assert_eq!(keys(b"\x1b[5~\x1b[6~\r"), [PageUp, PageDown, Enter]);
        assert_eq!(keys(b"\x1b[Xj"), [Down]);
        assert_eq!(keys(b"\n\t"), [Enter, Toggle]);
    }

    #[test]
    fn no_byte_of_a_longer_sequence_is_read_as_a_key() {
        use Key::{Cancel, Down, PageDown, Yes};
        // Modified arrows, function keys, a mouse report, a terminal's reply
        // to a colour query (OSC, ended by BEL or ST), a cut-off sequence.
        for seq in [
            &b"\x1b[1;5A"[..],
            b"\x1b[1;2C",
            b"\x1bOP",
            b"\x1b[15~",
            b"\x1b[<0;10;5M",
            b"\x1b[200~",
            b"\x1b]11;rgb:ffff/0000/0000\x07",
            b"\x1b]11;rgb:ffff/0000/0000\x1b\\",
            b"\x1bP1$r0m\x1b\\",
        ] {
            assert_eq!(keys(seq), [], "{seq:?}");
            let mut then = seq.to_vec();
            then.extend(b"j");
            assert_eq!(keys(&then), [Down], "{seq:?}");
        }
        // Every byte of a sequence is taken, however it ends, and only it.
        for seq in [
            &b"\x1b[?25l"[..],
            b"\x1b[?1049h",
            b"\x1bO5~",
            b"\x1b]0;yank\x07",
            b"\x1b]0;yes\x1b\\",
            b"\x1b]0;a\x1bnb\x07",
            b"\x1bPqdn\x1b\\",
        ] {
            assert_eq!(keys(seq), [], "{seq:?}");
            let mut then = seq.to_vec();
            then.push(b'y');
            assert_eq!(keys(&then), [Yes], "{seq:?}");
        }
        // A sequence's string ends only at BEL or at Esc followed by a backslash.
        assert_eq!(keys(b"\x1b]0;\x1bjj\x07"), []);
        assert_eq!(keys(b"\x1b]0;a\\j\x07"), []);
        assert_eq!(escape_sequence(b"]0;a\x1b\\"), (None, 6));
        assert_eq!(escape_sequence(b"]0;a\x1b\\y"), (None, 6));
        // Page keys only in their CSI form.
        assert_eq!(keys(b"\x1bO6~"), []);
        assert_eq!(keys(b"\x1b[6~"), [PageDown]);
        // A sequence cut off at the end of a read means nothing.
        assert_eq!(keys(b"\x1b[5"), []);
        assert_eq!(keys(b"\x1b[1;"), []);
        // Alt and a key is not that key; a lone Esc is Cancel.
        assert_eq!(keys(b"\x1by"), []);
        assert_eq!(keys(b"\x1b"), [Cancel]);
        assert_eq!(keys(b"y\x1b"), [Yes, Cancel]);
    }

    #[test]
    fn scrolling_moves_by_a_line_and_a_page() {
        let mut s = Screen::new(&lines(100), 80, 24);
        let first = |s: &Screen| s.frame(Duration::from_secs(1)).first().cloned().unwrap();
        s.key(Key::Down);
        assert_eq!(first(&s), "line 2");
        s.key(Key::PageDown);
        assert_eq!(first(&s), "line 22");
        s.key(Key::PageUp);
        s.key(Key::Up);
        assert_eq!(first(&s), "line 1");
        s.key(Key::Up);
        assert_eq!(first(&s), "line 1");
    }

    #[test]
    fn d_switches_to_everything_signed_and_back_keeping_the_place() {
        let mut s = Screen::new(&lines(100), 80, 24);
        let first = |s: &Screen| s.frame(Duration::from_secs(1)).first().cloned().unwrap();
        let pos = |s: &Screen| s.frame(Duration::from_secs(1)).get(20).cloned().unwrap();
        s.key(Key::PageDown);
        assert_eq!(first(&s), "line 21");
        assert!(pos(&s).contains("(summary view)"));
        assert_eq!(keys(b"d"), [Key::Detail]);
        assert_eq!(s.key(Key::Detail), None);
        assert_eq!(first(&s), "full 21");
        assert!(pos(&s).contains("(everything signed view)"));
        s.key(Key::Detail);
        assert_eq!(first(&s), "line 21");
        assert!(s
            .frame(Duration::from_secs(1))
            .iter()
            .any(|r| r.contains("d shows everything signed")));
    }

    #[test]
    fn a_shorter_view_keeps_the_place_inside_it() {
        let v = Views {
            normal: lines(100).normal,
            detail: lines(30).detail,
        };
        let mut s = Screen::new(&v, 80, 24);
        for _ in 0..4 {
            s.key(Key::PageDown);
        }
        s.key(Key::Detail);
        assert_eq!(
            s.frame(Duration::from_secs(1)).first().map(String::as_str),
            Some("full 11")
        );
    }

    #[test]
    fn wrapped_values_stay_under_their_column_and_are_whole() {
        let value = "v".repeat(150);
        let rows = wrap(
            &[Line::hanging(
                Style::Plain,
                16,
                format!("    command     {value}"),
            )],
            60,
        );
        assert_eq!(rows.len(), 4);
        for (_, r) in rows.iter().skip(1) {
            assert!(
                r.starts_with(&" ".repeat(16)) && !r.starts_with(&" ".repeat(17)),
                "{r:?}"
            );
            assert!(r.chars().count() <= 60);
        }
        let joined: String = rows
            .iter()
            .enumerate()
            .map(|(i, (_, r))| if i == 0 { r.as_str() } else { &r[16..] })
            .collect();
        assert_eq!(joined, format!("    command     {value}"));
    }

    #[test]
    fn a_hang_is_at_most_half_the_width() {
        let rows = wrap(&[Line::hanging(Style::Plain, 50, "z".repeat(100))], 60);
        assert_eq!(
            rows.get(1).map(|(_, r)| r.clone()),
            Some(" ".repeat(30) + &"z".repeat(30))
        );
    }

    #[test]
    fn each_kind_has_its_colour_and_plain_text_has_none() {
        let v = Views {
            normal: [
                Style::New,
                Style::Changed,
                Style::Removed,
                Style::Dim,
                Style::Plain,
            ]
            .into_iter()
            .map(|st| Line::new(st, "x".into()))
            .collect(),
            detail: vec![],
        };
        let f = Screen::new(&v, 80, 24).frame(Duration::from_secs(1));
        assert_eq!(
            f[..5],
            [
                "\x1b[1;32mx\x1b[0m",
                "\x1b[1;33mx\x1b[0m",
                "\x1b[1;31mx\x1b[0m",
                "\x1b[2mx\x1b[0m",
                "x"
            ]
        );
    }

    #[test]
    fn the_selection_shows_and_no_is_selected_first() {
        let mut s = Screen::new(&lines(3), 80, 24);
        let last = |s: &Screen| plain(s.frame(Duration::from_secs(9)).last().unwrap());
        assert_eq!(last(&s), "   Yes    [ No ]");
        s.key(Key::Left);
        assert_eq!(last(&s), "  [ Yes ]    No ");
    }

    #[test]
    fn the_countdown_is_on_every_frame_while_scrolling() {
        let mut s = Screen::new(&lines(100), 40, 24);
        let left = Duration::from_millis(179_100);
        for k in [
            Key::PageDown,
            Key::PageDown,
            Key::Down,
            Key::PageDown,
            Key::PageDown,
            Key::PageDown,
            Key::Up,
        ] {
            s.key(k);
            let f = s.frame(left);
            assert_eq!(f.len(), 24);
            assert!(f.iter().any(|r| r.contains("Time left: 3:00")), "{f:?}");
        }
    }

    #[test]
    fn scrolling_reaches_every_line_and_stops_at_the_end() {
        let mut s = Screen::new(&lines(50), 80, 24);
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..10 {
            seen.extend(
                s.frame(Duration::from_secs(1))
                    .into_iter()
                    .filter(|r| r.starts_with("line ")),
            );
            s.key(Key::PageDown);
        }
        assert_eq!(seen.len(), 50);
        let f = s.frame(Duration::from_secs(1));
        assert_eq!(f.get(19).map(String::as_str), Some("line 50"));
        assert!(f
            .iter()
            .any(|r| r.contains("lines 31-50 of 50 (summary view)")));
    }

    #[test]
    fn a_long_line_is_wrapped_whole() {
        let long = format!("command: {}", "x".repeat(300));
        let s = Screen::new(
            &Views {
                normal: vec![Line::new(Style::Plain, long.clone())],
                detail: vec![],
            },
            80,
            24,
        );
        let joined: String = s
            .frame(Duration::from_secs(1))
            .iter()
            .take(4)
            .cloned()
            .collect();
        assert_eq!(joined, long);
    }

    /// The cells a drawn row takes, its colour codes left out.
    fn width_of(row: &str) -> usize {
        let mut n = 0;
        let mut in_sgr = false;
        for c in row.chars() {
            match (in_sgr, c) {
                (false, '\x1b') => in_sgr = true,
                (true, 'm') => in_sgr = false,
                (true, _) => {}
                (false, c) => n += cells(c),
            }
        }
        n
    }

    #[test]
    fn a_row_is_filled_to_exactly_the_width() {
        assert_eq!(cells('a'), 1);
        assert_eq!(cells('\u{e9}'), 2);
        assert_eq!(cells('\u{ff21}'), 2);
        let rows = wrap(&[Line::new(Style::Plain, "abcd\u{e9}f".into())], 4);
        let rows: Vec<&str> = rows.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(rows, ["abcd", "\u{e9}f"]);
        let rows = wrap(&[Line::new(Style::Plain, "ab\u{e9}\u{e9}".into())], 4);
        let rows: Vec<&str> = rows.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(rows, ["ab\u{e9}", "\u{e9}"]);
    }

    #[test]
    fn wide_characters_never_take_a_row_past_the_edge() {
        // An app whose name and command are full-width characters, before
        // an app that must stay reachable.
        let wide = "\u{ff21}".repeat(150);
        let v = Views {
            normal: vec![
                Line::new(Style::New, "+ NEW evil".into()),
                Line::hanging(Style::Plain, 16, format!("    command     {wide}")),
                Line::new(Style::Plain, "last".into()),
            ],
            detail: vec![Line::new(Style::Plain, wide.clone())],
        };
        for (cols, height) in [(80, 24), (30, 10), (4, 6), (7, 6)] {
            let mut s = Screen::new(&v, cols, height);
            for _ in 0..2 {
                for k in [
                    Key::Down,
                    Key::Down,
                    Key::PageDown,
                    Key::PageDown,
                    Key::Detail,
                ] {
                    let f = s.frame(Duration::from_secs(9));
                    assert_eq!(f.len(), height.max(FOOTER + 1));
                    let edge = cols.max(MIN_WIDTH);
                    for (i, r) in f.iter().enumerate().take(f.len() - 1) {
                        assert!(width_of(r) <= edge, "{cols}x{height} row {i}: {r}");
                    }
                    s.key(k);
                }
            }
        }
        // Nothing is lost: the rows hold every character, in order.
        let rows = wrap(&v.normal[1..2], 80);
        let joined: String = rows.iter().map(|(_, r)| r.trim_start()).collect();
        assert_eq!(joined, format!("command     {wide}"));
        assert_eq!(width_of(&rows[0].1), 80);
        assert!(rows
            .iter()
            .skip(1)
            .all(|(_, r)| r.starts_with(&" ".repeat(16))));
    }

    #[test]
    fn a_resize_lays_the_list_out_again_and_keeps_the_answer_open() {
        let v = lines(30);
        let mut s = Screen::new(&v, 80, 24);
        let mut inputs = idle(QUIET_TICKS)
            .chain([
                Input::Resize(20, 10),
                Input::Bytes(b"\x1b[6~".to_vec()),
                Input::Resize(80, 40),
            ])
            .collect::<Vec<_>>()
            .into_iter();
        let mut frames = Vec::new();
        let a = run(
            &mut s,
            || Some(Duration::from_secs(9)),
            || inputs.next().unwrap_or(Input::Closed),
            |f| frames.push(f.to_vec()),
        );
        assert_eq!(a, Answer::No);
        let frames = frames.split_off(QUIET_TICKS as usize);
        let heights: Vec<usize> = frames.iter().map(Vec::len).collect();
        assert_eq!(heights, [24, 10, 10, 40]);
        assert!(
            frames[1].iter().all(|r| width_of(r) <= 20),
            "{:?}",
            frames[1]
        );
        assert!(frames[2][0].contains("line 7"), "{:?}", frames[2]);
        assert!(
            frames[3][0].contains("line 1"),
            "scrolled back within the list"
        );
    }

    #[test]
    fn the_clock_rounds_up_and_ends_at_zero() {
        assert_eq!(clock(Duration::from_mins(3)), "3:00");
        assert_eq!(clock(Duration::from_millis(61_001)), "1:02");
        assert_eq!(clock(Duration::from_millis(1)), "0:01");
        assert_eq!(clock(Duration::ZERO), "0:00");
    }

    /// Run with relaunchd reporting `times` in turn (then nothing) and the
    /// person typing `typed` in turn (then idle); the answer and every frame.
    fn session(times: &[Option<u64>], typed: &[&[u8]]) -> (Answer, Vec<Vec<String>>) {
        let mut s = Screen::new(&lines(30), 80, 24);
        // The quiet ticks before typing counts are drawn with the first time.
        let mut times = std::iter::repeat_n(times.first().copied().flatten(), QUIET_TICKS as usize)
            .chain(times.iter().copied());
        // After what was typed: a few idle ticks, then the terminal closes,
        // so a screen that ignores relaunchd's time ends (as No) and fails.
        let mut typed = std::iter::repeat_with(|| Input::Idle)
            .take(QUIET_TICKS as usize)
            .chain(typed.iter().map(|b| Input::Bytes(b.to_vec())))
            .chain(std::iter::repeat_with(|| Input::Idle).take(10));
        let mut frames = Vec::new();
        let a = run(
            &mut s,
            || times.next().flatten().map(Duration::from_millis),
            || typed.next().unwrap_or(Input::Closed),
            |f| frames.push(f.to_vec()),
        );
        let quiet = frames.len().min(QUIET_TICKS as usize);
        (a, frames.split_off(quiet))
    }

    #[test]
    fn the_countdown_is_relaunchds_time_at_every_redraw() {
        let (a, frames) = session(
            &[Some(179_000), Some(120_500), Some(59_000), Some(1), None],
            &[b" ", b"", b"\x1b[6~"],
        );
        assert_eq!(a, Answer::Expired);
        let shown: Vec<String> = frames
            .iter()
            .map(|f| f.iter().find(|r| r.contains("Time left")).unwrap().clone())
            .collect();
        for (row, t) in shown.iter().zip(["2:59", "2:01", "0:59", "0:01"]) {
            assert!(row.contains(&format!("Time left: {t}")), "{row}");
        }
        assert_eq!(shown.len(), 4);
    }

    #[test]
    fn expiry_ends_the_screen_even_mid_choice_and_a_closed_terminal_is_no() {
        assert_eq!(session(&[Some(5000), Some(0)], &[b"\t"]).0, Answer::Expired);
        assert_eq!(session(&[None], &[]).0, Answer::Expired);
        assert_eq!(
            session(&[Some(5000), Some(4000), Some(3000)], &[b"", b"y", b"\r"]).0,
            Answer::Yes
        );
        let mut s = Screen::new(&lines(3), 80, 24);
        let a = run(
            &mut s,
            || Some(Duration::from_secs(9)),
            || Input::Closed,
            |_| {},
        );
        assert_eq!(a, Answer::No);
    }

    /// Run with plenty of time and these inputs; the answer, if any.
    fn typed(inputs: Vec<Input>) -> Answer {
        let mut s = Screen::new(&lines(3), 80, 24);
        let mut inputs = inputs.into_iter();
        run(
            &mut s,
            || Some(Duration::from_secs(60)),
            || inputs.next().unwrap_or(Input::Closed),
            |_| {},
        )
    }

    fn idle(n: u32) -> impl Iterator<Item = Input> {
        std::iter::repeat_with(|| Input::Idle).take(n as usize)
    }

    #[test]
    fn typing_under_way_when_the_list_appears_never_answers() {
        let bytes = |b: &[u8]| Input::Bytes(b.to_vec());
        // Typed with no pause: dropped, however it ends.
        let burst: Vec<Input> = [&b"pass"[..], b"y", b"\r", b"\x1b[D\r"]
            .map(bytes)
            .into_iter()
            .collect();
        assert_eq!(typed(burst), Answer::No, "the terminal closed unanswered");
        // A pause shorter than the quiet time starts it again.
        let mut v: Vec<Input> = vec![bytes(b"ab")];
        v.extend(idle(QUIET_TICKS - 1));
        v.push(bytes(b"y\r"));
        assert_eq!(typed(v), Answer::No);
        // Once it has been quiet, a key counts.
        let mut v: Vec<Input> = vec![bytes(b"ab")];
        v.extend(idle(QUIET_TICKS));
        v.push(bytes(b"y\r"));
        assert_eq!(typed(v), Answer::Yes);
    }

    #[test]
    fn an_escape_sequence_split_between_reads_is_read_whole() {
        let bytes = |b: &[u8]| Input::Bytes(b.to_vec());
        let quiet = || idle(QUIET_TICKS);
        // Shift-Tab split after Esc and after the bracket: one Toggle, not Cancel.
        let v: Vec<Input> = quiet()
            .chain([bytes(b"\x1b"), bytes(b"[Z"), bytes(b"\r")])
            .collect();
        assert_eq!(typed(v), Answer::Yes);
        let v: Vec<Input> = quiet().chain([bytes(b"\x1b["), bytes(b"Z\r")]).collect();
        assert_eq!(typed(v), Answer::Yes);
        // A string split across reads: none of its bytes is a key.
        let v: Vec<Input> = quiet()
            .chain([bytes(b"\x1b]0;y"), bytes(b"\r\x07y\r")])
            .collect();
        assert_eq!(typed(v), Answer::Yes);
        let v: Vec<Input> = quiet()
            .chain([bytes(b"\x1b]0;"), bytes(b"y\r\x07"), bytes(b"\r")])
            .collect();
        assert_eq!(typed(v), Answer::No);
        // A lone Esc is Cancel once nothing follows it.
        let v: Vec<Input> = quiet().chain([bytes(b"y\x1b")]).chain(idle(1)).collect();
        assert_eq!(typed(v), Answer::No);
        assert_eq!(whole_keys(b"ab\x1b[1;"), 2);
        assert_eq!(whole_keys(b"ab\x1b[A"), 5);
        assert_eq!(whole_keys(b"\x1b]0;x\x1b\\z"), 8);
        assert_eq!(whole_keys(b"\x1b]0;x"), 0);
        assert_eq!(whole_keys(b"\x1b"), 0);
        assert_eq!(whole_keys(b"\x1bx"), 2);
        // A malformed CSI ends at its first byte that is no parameter.
        assert_eq!(whole_keys(b"\x1b[1\x01x"), 5);
        // After a whole string the count goes on from its end.
        assert_eq!(whole_keys(b"ab\x1b]xy\x07"), 7);
    }

    #[test]
    fn the_screen_ends_when_relaunchd_stops_waiting() {
        assert!(expired(None));
        assert!(expired(Some(Duration::ZERO)));
        assert!(!expired(Some(Duration::from_millis(1))));
    }
}
