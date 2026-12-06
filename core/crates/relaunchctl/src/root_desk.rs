//! The terminal and bus side of `authorize-changes` (prototype).

use crate::bus::Session;
use crate::confirm::{parse, Desk, Shown};
use std::io::{BufRead as _, BufReader, Write as _};
use std::time::{Duration, Instant};

const PAGE: usize = 20;
const WAIT_FOR_CHANGE: Duration = Duration::from_secs(30);

/// relaunchd over the system bus, and the controlling terminal.
pub struct RootDesk {
    /// The user whose change is reviewed, from `SUDO_UID`.
    pub uid: u32,
    /// The bus session.
    pub session: Session,
    /// Runs the async bus calls from this blocking thread.
    pub handle: tokio::runtime::Handle,
    tty: BufReader<std::fs::File>,
}

impl RootDesk {
    /// Open the controlling terminal for answers.
    ///
    /// # Errors
    ///
    /// No terminal.
    pub fn new(uid: u32, session: Session, handle: tokio::runtime::Handle) -> Result<Self, String> {
        let tty = std::fs::File::open("/dev/tty").map_err(|e| format!("no terminal: {e}"))?;
        Ok(RootDesk {
            uid,
            session,
            handle,
            tty: BufReader::new(tty),
        })
    }

    fn line(&mut self) -> String {
        let mut s = String::new();
        let _ = self.tty.read_line(&mut s);
        s
    }
}

/// Write `lines`, stopping after every [`PAGE`] lines that are not the last
/// for `wait` (Enter on the terminal).
fn page(lines: &[String], out: &mut impl std::io::Write, mut wait: impl FnMut()) {
    for (i, l) in lines.iter().enumerate() {
        let _ = writeln!(out, "{l}");
        let done = i + 1;
        if done % PAGE == 0 && done < lines.len() {
            let _ = write!(out, "-- {} more lines: press Enter --", lines.len() - done);
            let _ = out.flush();
            wait();
        }
    }
}

/// Only a typed `yes` confirms.
fn is_yes(answer: &str) -> bool {
    answer.trim().eq_ignore_ascii_case("yes")
}

impl Desk for RootDesk {
    fn fetch(&mut self) -> Result<Option<Shown>, String> {
        let until = Instant::now() + WAIT_FOR_CHANGE;
        loop {
            let (p, b, d) = self
                .handle
                .block_on(self.session.proxy().pending_review(self.uid))
                .map_err(|e| format!("relaunchd: {e}"))?;
            if !p.is_empty() {
                return parse(&p, &b, &d).map(Some);
            }
            if Instant::now() >= until {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    fn show(&mut self, lines: &[String]) {
        let mut out = std::io::stdout();
        let tty = &mut self.tty;
        page(lines, &mut out, || {
            let _ = tty.read_line(&mut String::new());
        });
    }

    fn ask(&mut self) -> bool {
        let mut out = std::io::stdout();
        let _ = write!(
            out,
            "\nConfirm changes? Type yes to sign this list, anything else to refuse: "
        );
        let _ = out.flush();
        is_yes(&self.line())
    }

    fn decide(&mut self, shown: &[u8; 32], yes: bool) -> Result<(), String> {
        self.handle
            .block_on(self.session.proxy().decide(self.uid, shown.to_vec(), yes))
            .map_err(|e| format!("relaunchd refused the answer: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paged(n: usize) -> (String, usize) {
        let lines: Vec<String> = (1..=n).map(|i| format!("l{i}")).collect();
        let mut out = Vec::new();
        let mut waits = 0;
        page(&lines, &mut out, || waits += 1);
        (String::from_utf8(out).unwrap(), waits)
    }

    #[test]
    fn every_line_is_written_and_each_full_page_but_the_last_waits() {
        let (out, waits) = paged(45);
        assert_eq!(waits, 2);
        assert!(out.contains("l20\n-- 25 more lines: press Enter --l21\n"));
        assert!(out.contains("l40\n-- 5 more lines: press Enter --l41\n"));
        assert!(out.ends_with("l45\n"));
        assert_eq!(paged(40).1, 1);
        assert_eq!(paged(20).1, 0);
        assert_eq!(paged(19).1, 0);
        assert_eq!(paged(21).1, 1);
    }

    #[test]
    fn only_yes_confirms() {
        assert!(is_yes("yes\n"));
        assert!(is_yes(" YES "));
        for no in ["", "\n", "y", "no", "yes please", "ye"] {
            assert!(!is_yes(no), "{no:?}");
        }
    }
}
