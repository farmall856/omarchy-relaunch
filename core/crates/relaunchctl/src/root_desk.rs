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
        for (i, l) in lines.iter().enumerate() {
            let _ = writeln!(out, "{l}");
            if (i + 1) % PAGE == 0 && i + 1 < lines.len() {
                let _ = write!(out, "-- {} more lines: press Enter --", lines.len() - i - 1);
                let _ = out.flush();
                self.line();
            }
        }
    }

    fn ask(&mut self) -> bool {
        let mut out = std::io::stdout();
        let _ = write!(
            out,
            "\nConfirm changes? Type yes to sign this list, anything else to refuse: "
        );
        let _ = out.flush();
        self.line().trim().eq_ignore_ascii_case("yes")
    }

    fn decide(&mut self, shown: &[u8; 32], yes: bool) -> Result<(), String> {
        self.handle
            .block_on(self.session.proxy().decide(self.uid, shown.to_vec(), yes))
            .map_err(|e| format!("relaunchd refused the answer: {e}"))
    }
}
