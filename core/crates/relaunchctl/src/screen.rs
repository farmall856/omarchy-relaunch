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
    /// `y`: answer Yes at once.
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
}

/// The keys in bytes read from a raw terminal. A lone Esc is Cancel; an
/// unknown sequence is ignored.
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
            0x1b => match (bytes.get(i), bytes.get(i + 1)) {
                (Some(b'[' | b'O'), Some(&c)) => {
                    i += 2;
                    match c {
                        b'A' => Some(Key::Up),
                        b'B' => Some(Key::Down),
                        b'C' => Some(Key::Right),
                        b'D' => Some(Key::Left),
                        b'Z' => Some(Key::Toggle),
                        // The `~` that ends these is ignored like any byte.
                        b'5' | b'6' => Some(if c == b'5' {
                            Key::PageUp
                        } else {
                            Key::PageDown
                        }),
                        _ => None,
                    }
                }
                _ => Some(Key::Cancel),
            },
            _ => None,
        };
        out.extend(key);
    }
    out
}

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
}

/// Run the screen until an answer. Each round reads the time left from
/// relaunchd (`left`, the one deadline; there is no local timer), ends as
/// [`Answer::Expired`] when relaunchd no longer waits, draws, then waits one
/// tick for input.
pub fn run(
    screen: &mut Screen,
    mut left: impl FnMut() -> Option<Duration>,
    mut input: impl FnMut() -> Input,
    mut draw: impl FnMut(&[String]),
) -> Answer {
    loop {
        let now = left();
        let Some(time) = now.filter(|_| !expired(now)) else {
            return Answer::Expired;
        };
        draw(&screen.frame(time));
        match input() {
            Input::Bytes(b) => {
                if let Some(a) = keys(&b).into_iter().find_map(|k| screen.key(k)) {
                    return a;
                }
            }
            Input::Idle => {}
            Input::Closed => return Answer::No,
        }
    }
}

/// The screen's state.
pub struct Screen {
    rows: Vec<String>,
    body: usize,
    top: usize,
    yes: bool,
}

/// Rows under the list: the scroll hint, the question with the countdown,
/// and the choice.
const FOOTER: usize = 4;

impl Screen {
    /// A screen for `lines`, `width` x `height` characters, No selected.
    #[must_use]
    pub fn new(lines: &[String], width: usize, height: usize) -> Self {
        let width = width.max(20);
        let rows = lines
            .iter()
            .flat_map(|l| {
                let chars: Vec<char> = l.chars().collect();
                if chars.is_empty() {
                    vec![String::new()]
                } else {
                    chars.chunks(width).map(|c| c.iter().collect()).collect()
                }
            })
            .collect();
        Screen {
            rows,
            body: height.saturating_sub(FOOTER).max(1),
            top: 0,
            yes: false,
        }
    }

    fn last_top(&self) -> usize {
        self.rows.len().saturating_sub(self.body)
    }

    /// Apply a key; the answer if it ends the review.
    pub fn key(&mut self, key: Key) -> Option<Answer> {
        match key {
            Key::Yes => return Some(Answer::Yes),
            Key::No | Key::Cancel => return Some(Answer::No),
            Key::Enter => return Some(if self.yes { Answer::Yes } else { Answer::No }),
            Key::Toggle => self.yes = !self.yes,
            Key::Left => self.yes = true,
            Key::Right => self.yes = false,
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
        let end = (self.top + self.body).min(self.rows.len());
        let mut out: Vec<String> = self.rows.get(self.top..end).unwrap_or_default().to_vec();
        out.resize(self.body, String::new());
        out.push(if self.rows.len() > self.body {
            format!(
                "-- lines {}-{} of {}: Up/Down or PgUp/PgDn to scroll --",
                self.top + 1,
                end,
                self.rows.len()
            )
        } else {
            String::new()
        });
        out.push(String::new());
        out.push(format!(
            "Confirm changes?  Time left: {}  (then nothing is signed)",
            clock(left)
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

    fn lines(n: usize) -> Vec<String> {
        (1..=n).map(|i| format!("line {i}")).collect()
    }

    fn plain(s: &str) -> String {
        s.replace("\x1b[7m", "[").replace("\x1b[0m", "]")
    }

    fn answer(bytes: &[u8]) -> Option<Answer> {
        let mut s = Screen::new(&lines(3), 80, 24);
        keys(bytes).into_iter().find_map(|k| s.key(k))
    }

    #[test]
    fn y_and_n_answer_at_once() {
        assert_eq!(answer(b"y"), Some(Answer::Yes));
        assert_eq!(answer(b"Y"), Some(Answer::Yes));
        assert_eq!(answer(b"n"), Some(Answer::No));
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
        assert_eq!(keys(b"\x1b[5\x1b[6"), [PageUp, PageDown]);
        assert_eq!(keys(b"\x1b[Xj"), [Down]);
        assert_eq!(keys(b"\n\t"), [Enter, Toggle]);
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
    fn the_scroll_hint_shows_only_when_the_list_does_not_fit() {
        let hint = |n: usize| {
            Screen::new(&lines(n), 80, 24)
                .frame(Duration::from_secs(1))
                .iter()
                .any(|r| r.contains("to scroll"))
        };
        assert!(!hint(20));
        assert!(hint(21));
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
        assert!(f.iter().any(|r| r.contains("lines 31-50 of 50")));
    }

    #[test]
    fn a_long_line_is_wrapped_whole() {
        let long = format!("command: {}", "x".repeat(300));
        let s = Screen::new(std::slice::from_ref(&long), 80, 24);
        let joined: String = s
            .frame(Duration::from_secs(1))
            .iter()
            .take(4)
            .cloned()
            .collect();
        assert_eq!(joined, long);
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
        let mut times = times.iter().copied();
        // After what was typed: a few idle ticks, then the terminal closes,
        // so a screen that ignores relaunchd's time ends (as No) and fails.
        let mut typed = typed
            .iter()
            .map(|b| Input::Bytes(b.to_vec()))
            .chain(std::iter::repeat_with(|| Input::Idle).take(10));
        let mut frames = Vec::new();
        let a = run(
            &mut s,
            || times.next().flatten().map(Duration::from_millis),
            || typed.next().unwrap_or(Input::Closed),
            |f| frames.push(f.to_vec()),
        );
        (a, frames)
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
            session(&[Some(5000), Some(4000)], &[b"", b"y"]).0,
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

    #[test]
    fn the_screen_ends_when_relaunchd_stops_waiting() {
        assert!(expired(None));
        assert!(expired(Some(Duration::ZERO)));
        assert!(!expired(Some(Duration::from_millis(1))));
    }
}
