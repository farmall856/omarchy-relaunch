//! The terminal and bus side of `authorize-changes` (prototype).

use crate::bus::Session;
use crate::confirm::{parse, Desk, Shown};
use crate::screen::{run, Answer, Input, Screen, Views};
use std::io::{Read as _, Write as _};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How often the countdown is read from relaunchd and redrawn.
const TICK: Duration = Duration::from_millis(250);
const WAIT_FOR_CHANGE: Duration = Duration::from_secs(30);

/// relaunchd over the system bus, and the controlling terminal.
pub struct RootDesk {
    /// The user whose change is reviewed, from `SUDO_UID`.
    pub uid: u32,
    /// The bus session.
    pub session: Session,
    /// Runs the async bus calls from this blocking thread.
    pub handle: tokio::runtime::Handle,
    tty: std::fs::File,
}

impl RootDesk {
    /// Open the controlling terminal, read and write: the list is drawn on
    /// the same terminal the answer is read from, never on standard output,
    /// which may be redirected away from the person answering.
    ///
    /// # Errors
    ///
    /// No terminal.
    pub fn new(uid: u32, session: Session, handle: tokio::runtime::Handle) -> Result<Self, String> {
        let tty = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .map_err(|e| format!("no terminal: {e}"))?;
        if !nix::unistd::isatty(&tty).unwrap_or(false) {
            return Err("no terminal: /dev/tty is not one".into());
        }
        Ok(RootDesk {
            uid,
            session,
            handle,
            tty,
        })
    }

    /// The time relaunchd will still wait for the change whose digest is
    /// `shown`; `None` once it waits for nothing, or for another change.
    fn remaining(&self, shown: &[u8; 32]) -> Option<Duration> {
        let (p, _, d, ms) = self
            .handle
            .block_on(self.session.proxy().pending_review(self.uid))
            .ok()?;
        (!p.is_empty() && d.as_slice() == shown).then(|| Duration::from_millis(ms))
    }
}

/// `stty` on the controlling terminal, by absolute path (sudo cleared PATH).
fn stty(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("/usr/bin/stty")
        .args(["-F", "/dev/tty"])
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// The terminal in key-at-a-time mode on its alternate screen with line
/// wrap off, so no row can scroll another away; put back as it was when
/// dropped. Anything typed before it (during sudo or the fetch) is
/// discarded, so only a key pressed with the list on screen can answer.
struct Raw {
    saved: String,
    tty: std::fs::File,
}

impl Raw {
    fn enter(tty: &std::fs::File) -> Option<Self> {
        let saved = stty(&["-g"])?;
        let mut tty = tty.try_clone().ok()?;
        stty(&["-icanon", "-echo", "-isig", "min", "1", "time", "0"])?;
        let _ = write!(tty, "\x1b[?1049h\x1b[?25l\x1b[?7l");
        let _ = tty.flush();
        let raw = Raw { saved, tty };
        nix::sys::termios::tcflush(&raw.tty, nix::sys::termios::FlushArg::TCIFLUSH).ok()?;
        Some(raw)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = write!(self.tty, "\x1b[?7h\x1b[?25h\x1b[?1049l");
        let _ = self.tty.flush();
        let _ = stty(&[&self.saved]);
    }
}

/// Rows and columns of the terminal; 24x80 when unknown.
fn size() -> (usize, usize) {
    stty(&["size"])
        .and_then(|s| {
            let (r, c) = s.split_once(' ')?;
            Some((r.parse().ok()?, c.parse().ok()?))
        })
        .unwrap_or((24, 80))
}

/// Each row at its own position: nothing is drawn with a newline, so
/// nothing scrolls.
fn draw(out: &mut std::fs::File, rows: &[String]) {
    for (i, r) in rows.iter().enumerate() {
        let _ = write!(out, "\x1b[{};1H\x1b[2K{r}", i + 1);
    }
    let _ = out.flush();
}

impl Desk for RootDesk {
    fn fetch(&mut self) -> Result<Option<Shown>, String> {
        let until = Instant::now() + WAIT_FOR_CHANGE;
        loop {
            let (p, b, d, _) = self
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

    fn confirm(&mut self, views: &Views, shown: &[u8; 32]) -> Answer {
        let (rows, cols) = size();
        let mut screen = Screen::new(views, cols, rows);
        let (Ok(mut tty), Ok(mut out)) = (self.tty.try_clone(), self.tty.try_clone()) else {
            return Answer::No;
        };
        let Some(_raw) = Raw::enter(&self.tty) else {
            return Answer::No;
        };
        let mut seen = (cols, rows);
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            while let Ok(n @ 1..) = tty.read(&mut buf) {
                if tx.send(buf.get(..n).unwrap_or_default().to_vec()).is_err() {
                    break;
                }
            }
        });
        run(
            &mut screen,
            || self.remaining(shown),
            || {
                let (rows, cols) = size();
                if (cols, rows) != seen {
                    seen = (cols, rows);
                    return Input::Resize(cols, rows);
                }
                match rx.recv_timeout(TICK) {
                    Ok(bytes) => Input::Bytes(bytes),
                    Err(mpsc::RecvTimeoutError::Timeout) => Input::Idle,
                    Err(mpsc::RecvTimeoutError::Disconnected) => Input::Closed,
                }
            },
            |rows| draw(&mut out, rows),
        )
    }

    fn decide(&mut self, shown: &[u8; 32], yes: bool) -> Result<(), String> {
        self.handle
            .block_on(self.session.proxy().decide(self.uid, shown.to_vec(), yes))
            .map_err(|e| format!("relaunchd refused the answer: {e}"))
    }
}
