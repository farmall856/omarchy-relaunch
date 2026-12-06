//! Root confirmation of a change (prototype). Authorize waits here instead of
//! asking polkit. A root program, started by the user through sudo, fetches the
//! waiting document with [`RootConfirm::review`], shows it in full, and answers
//! with [`RootConfirm::decide`] giving the digest of the document it showed.
//! Only that digest can be confirmed: the engine then signs the document whose
//! digest it is, so root signs only what the user saw.

use crate::engine::{AuthRequest, Review};
use relaunch_core::SignedConfig;
use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// What a reviewer receives: the document to be signed, the base it
/// replaces, and the digest the signature will cover.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The proposal exactly as it will be signed.
    pub proposal: SignedConfig,
    /// The verified base it replaces.
    pub base: SignedConfig,
    /// SHA-256 of the proposal's canonical bytes.
    pub digest: [u8; 32],
    /// Time left before relaunchd stops waiting, as of the fetch: the one
    /// deadline the reviewer's countdown shows.
    pub remaining: Duration,
}

struct Slot {
    until: Instant,
    pending: Pending,
    answer: Option<bool>,
}

#[derive(Default)]
struct State {
    slots: HashMap<u32, Slot>,
    /// Check ids cancelled before their wait started, oldest first.
    cancelled: VecDeque<String>,
}

/// Most early cancels kept; the oldest goes first. Purge's ids land here too
/// and are never waited on, so an old one must not crowd out a new one.
const EARLY_CANCELS: usize = 1024;

impl State {
    fn take_cancel(&mut self, id: &str) -> bool {
        let at = self.cancelled.iter().position(|c| c == id);
        at.and_then(|i| self.cancelled.remove(i)).is_some()
    }
}

impl Slot {
    /// Still waiting for an answer at `now`.
    fn open(&self, now: Instant) -> bool {
        self.answer.is_none() && now < self.until
    }
}

/// Why a decision was refused. Nothing is signed on any of these.
#[derive(Debug, PartialEq, Eq)]
pub enum DecideError {
    /// No change is waiting for this uid, or it was already answered.
    NothingWaiting,
    /// The digest is not the waiting document's: what was shown is not what
    /// would be signed.
    NotWhatWasShown,
}

/// The waiting room between Authorize and the root reviewer.
#[derive(Default)]
pub struct RootConfirm {
    state: Mutex<State>,
    changed: Condvar,
}

impl RootConfirm {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wait for root's answer to `req`, until its deadline or cancellation.
    ///
    /// # Errors
    ///
    /// No review document, a change already waiting for this uid, the
    /// deadline, or a cancellation.
    pub fn wait(&self, req: &AuthRequest<'_>) -> Result<bool, String> {
        let Some(Review {
            proposal,
            base,
            digest,
        }) = req.review.as_ref()
        else {
            return Err("nothing to review".into());
        };
        let until = Instant::now() + req.deadline;
        let mut st = self.lock();
        if st.take_cancel(req.cancellation_id) {
            return Err("authorization cancelled".into());
        }
        if st.slots.contains_key(&req.uid) {
            return Err("another change is waiting for confirmation".into());
        }
        st.slots.insert(
            req.uid,
            Slot {
                until,
                pending: Pending {
                    proposal: (*proposal).clone(),
                    base: (*base).clone(),
                    digest: **digest,
                    remaining: req.deadline,
                },
                answer: None,
            },
        );
        let result = loop {
            if st.take_cancel(req.cancellation_id) {
                break Err("authorization cancelled".to_string());
            }
            if let Some(a) = st.slots.get(&req.uid).and_then(|s| s.answer) {
                break Ok(a);
            }
            let now = Instant::now();
            if now >= until {
                break Err("authorization timed out".to_string());
            }
            st = self
                .changed
                .wait_timeout(st, until - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        st.slots.remove(&req.uid);
        result
    }

    /// The change waiting for `uid`'s confirmation, if any.
    #[must_use]
    pub fn review(&self, uid: u32) -> Option<Pending> {
        let st = self.lock();
        let now = Instant::now();
        st.slots.get(&uid).filter(|s| s.open(now)).map(|s| Pending {
            remaining: s.until - now,
            ..s.pending.clone()
        })
    }

    /// Answer `uid`'s waiting change. `shown` is the digest of the document
    /// the reviewer displayed; a Yes is accepted only for that exact
    /// document. A No needs no digest match. Nothing is answered once the
    /// deadline has passed, even before the waiting side has woken to see it.
    ///
    /// # Errors
    ///
    /// [`DecideError`]; nothing is answered.
    pub fn decide(&self, uid: u32, shown: &[u8; 32], yes: bool) -> Result<(), DecideError> {
        let mut st = self.lock();
        let slot = st
            .slots
            .get_mut(&uid)
            .filter(|s| s.open(Instant::now()))
            .ok_or(DecideError::NothingWaiting)?;
        if yes && &slot.pending.digest != shown {
            return Err(DecideError::NotWhatWasShown);
        }
        slot.answer = Some(yes);
        drop(st);
        self.changed.notify_all();
        Ok(())
    }

    /// Cancel the wait with this check id, now or when it starts.
    pub fn cancel_id(&self, id: &str) {
        let mut st = self.lock();
        if !st.cancelled.iter().any(|c| c == id) {
            if st.cancelled.len() >= EARLY_CANCELS {
                st.cancelled.pop_front();
            }
            st.cancelled.push_back(id.to_string());
        }
        drop(st);
        self.changed.notify_all();
    }
}

/// Only a caller whose bus uid is root may review or answer a change.
///
/// # Errors
///
/// Any other uid.
pub fn root_only(caller_uid: u32) -> Result<(), &'static str> {
    if caller_uid == 0 {
        Ok(())
    } else {
        Err("root only")
    }
}

/// A [`RootConfirm`] answers Authorize; it never answers Purge.
impl crate::engine::Authenticator for std::sync::Arc<RootConfirm> {
    fn authorize(&self, req: AuthRequest<'_>) -> Result<bool, String> {
        match req.action {
            crate::engine::AuthAction::Authorize => self.wait(&req),
            crate::engine::AuthAction::Purge => Err("purge is not confirmed here".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::AuthAction;
    use std::sync::Arc;
    use std::time::Duration;

    fn doc() -> SignedConfig {
        SignedConfig {
            v: 2,
            uid: 7,
            user: "u".into(),
            gen: 1,
            pre_launch_ms: 0,
            post_launch_ms: 0,
            entries: vec![],
        }
    }

    /// Run `wait` for `id` on a thread with a 2 s deadline.
    fn wait_on(
        rc: &Arc<RootConfirm>,
        id: &'static str,
    ) -> std::thread::JoinHandle<Result<bool, String>> {
        wait_for(rc, id, Duration::from_secs(2))
    }

    fn wait_for(
        rc: &Arc<RootConfirm>,
        id: &'static str,
        deadline: Duration,
    ) -> std::thread::JoinHandle<Result<bool, String>> {
        let rc = rc.clone();
        std::thread::spawn(move || {
            let (p, b) = (doc(), doc());
            let d = [1u8; 32];
            rc.wait(&AuthRequest {
                action: AuthAction::Authorize,
                uid: 7,
                sender: ":1.1",
                message: "",
                cancellation_id: id,
                deadline,
                review: Some(Review {
                    proposal: &p,
                    base: &b,
                    digest: &d,
                }),
            })
        })
    }

    fn until_waiting(rc: &RootConfirm) {
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while rc.review(7).is_none() {
            assert!(std::time::Instant::now() < until, "nothing came to wait");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_reviewer_sees_the_time_relaunchd_will_wait_and_nothing_after_it() {
        let rc = Arc::new(RootConfirm::default());
        let w = wait_for(&rc, "t", Duration::from_millis(400));
        until_waiting(&rc);
        let first = rc.review(7).unwrap().remaining;
        assert!(first <= Duration::from_millis(400) && first > Duration::ZERO);
        std::thread::sleep(Duration::from_millis(50));
        assert!(rc.review(7).unwrap().remaining < first);
        assert_eq!(w.join().unwrap(), Err("authorization timed out".into()));
        assert!(rc.review(7).is_none());
        assert_eq!(
            rc.decide(7, &[1; 32], true),
            Err(DecideError::NothingWaiting)
        );
    }

    #[test]
    fn no_answer_is_taken_after_the_deadline_even_before_the_wait_wakes() {
        let rc = RootConfirm::default();
        rc.lock().slots.insert(
            7,
            Slot {
                until: Instant::now(),
                pending: Pending {
                    proposal: doc(),
                    base: doc(),
                    digest: [1; 32],
                    remaining: Duration::ZERO,
                },
                answer: None,
            },
        );
        for yes in [true, false] {
            assert_eq!(
                rc.decide(7, &[1; 32], yes),
                Err(DecideError::NothingWaiting)
            );
        }
        assert!(rc.review(7).is_none());
        assert_eq!(rc.lock().slots.get(&7).and_then(|s| s.answer), None);
    }

    #[test]
    fn only_root_may_review_or_answer() {
        assert_eq!(root_only(0), Ok(()));
        for uid in [1, 1000, 65534, u32::MAX] {
            assert_eq!(root_only(uid), Err("root only"));
        }
    }

    #[test]
    fn a_cancel_that_arrives_before_the_wait_still_cancels_it() {
        let rc = Arc::new(RootConfirm::default());
        rc.cancel_id("a");
        assert_eq!(
            wait_on(&rc, "a").join().unwrap(),
            Err("authorization cancelled".into())
        );
    }

    #[test]
    fn early_cancels_are_bounded_and_a_new_one_always_counts() {
        let rc = Arc::new(RootConfirm::default());
        // Purge's ids are never waited on; they must not crowd out a check.
        for i in 0..EARLY_CANCELS + 5 {
            rc.cancel_id(&format!("purge{i}"));
        }
        assert_eq!(rc.lock().cancelled.len(), EARLY_CANCELS);
        rc.cancel_id("late");
        assert_eq!(
            wait_on(&rc, "late").join().unwrap(),
            Err("authorization cancelled".into())
        );
        // A cancel is used once: the next wait under that id is not cancelled.
        let w = wait_on(&rc, "late");
        until_waiting(&rc);
        rc.decide(7, &[1; 32], true).unwrap();
        assert_eq!(w.join().unwrap(), Ok(true));
        // A check that is already waiting is cancelled too.
        let w = wait_on(&rc, "now");
        until_waiting(&rc);
        rc.cancel_id("now");
        assert_eq!(w.join().unwrap(), Err("authorization cancelled".into()));
    }
}
