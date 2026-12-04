//! The polkit-backed `Authenticator`: the trusted-path credential check, with a
//! cancellation id and a lease-aligned deadline (reviewer M4).
//!
//! `CheckAuthorization` names a `system-bus-name` subject = the *caller's* unique
//! connection, so polkit resolves the subject to the calling process and runs
//! `AUTH_SELF` for that uid (fingerprint, then password — the installed polkit-1
//! PAM stack). The `00-` rule (spec §3) denies non-local/inactive callers first.
//!
//! The call is driven from the sync `Authenticator` trait via `handle.block_on`
//! on a `spawn_blocking` thread (not a runtime worker, so blocking is allowed),
//! and is bounded by a timeout equal to the transaction lease so a stuck or
//! malicious agent cannot pin the thread and the uid's one-transaction slot
//! indefinitely. Each call carries a unique cancellation id; `PolkitCanceller`
//! lets the engine fire `CancelCheckAuthorization` for a uid when its pending
//! transaction is invalidated (Purge, disconnect, denial). The polkit dialog is
//! not a trusted display surface (spec §1/D6), and the panel is user-writable
//! too. The message is computed here: a short form of the change, led by the
//! check code the review also shows, so the two can be compared.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use zbus::zvariant::{OwnedValue, Type, Value};
use zbus::Connection;

use crate::engine::{AuthAction, AuthRequest, Authenticator};

/// Bound on the remembered pre-dispatch cancellation ids. When full, the OLDEST
/// is evicted (never a bulk clear), so a still-live pre-dispatch cancellation is
/// not dropped wholesale (reviewer #3).
const MAX_CANCELLED_IDS: usize = 4096;

/// `(sa{sv})` — a polkit subject.
#[derive(Serialize, Type)]
struct Subject {
    kind: String,
    details: HashMap<String, OwnedValue>,
}

/// `(bba{ss})` — a polkit `AuthorizationResult`.
#[derive(Deserialize, Type)]
struct AuthzResult {
    is_authorized: bool,
    // Decoded by position for the (bba{ss}) shape; not otherwise used.
    _is_challenge: bool,
    _details: HashMap<String, String>,
}

const AUTHORITY_DEST: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY_IFACE: &str = "org.freedesktop.PolicyKit1.Authority";
/// The polkit action for committing an authority-expanding change.
pub const AUTHORIZE_ACTION_ID: &str = "io.github.laytonf.relaunch.authorize";
/// The polkit action for deleting the caller's key and state.
pub const PURGE_ACTION_ID: &str = "io.github.laytonf.relaunch.purge";

/// The polkit action that guards `action`.
#[must_use]
pub fn action_id(action: AuthAction) -> &'static str {
    match action {
        AuthAction::Authorize => AUTHORIZE_ACTION_ID,
        AuthAction::Purge => PURGE_ACTION_ID,
    }
}

/// `CheckAuthorizationFlags::AllowUserInteraction`.
const ALLOW_USER_INTERACTION: u32 = 0x1;

/// Owns the system-bus connection used for polkit and runs/cancels checks by
/// their cancellation id. Cancellation is keyed on the id, not the uid
/// (reviewer M4/#2): completing one check never disturbs another, and an id
/// cancelled before its check dispatches is remembered in `cancelled`. Shared
/// (Arc) between the `Authenticator` and the engine's invalidation hook.
struct Coord {
    /// Checks currently dispatched (id -> its abort signal). An entry is removed
    /// when the check completes (retire only COMPLETED ids, reviewer #3).
    inflight: HashMap<String, Arc<Notify>>,
    /// Cancellations that arrived before their check registered. Bounded; oldest
    /// evicted, never bulk-cleared.
    pre: HashSet<String>,
    order: VecDeque<String>,
}

/// Runs polkit checks by cancellation id and cancels them on invalidation.
pub struct PolkitCanceller {
    bus: Connection,
    handle: tokio::runtime::Handle,
    coord: Mutex<Coord>,
}

/// Removes an in-flight registration on drop, so a panic in the check cannot
/// leave a stale id (reviewer D1).
struct InflightGuard<'a> {
    canceller: &'a PolkitCanceller,
    id: String,
}
impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        self.canceller.lock_coord().inflight.remove(&self.id);
    }
}

impl PolkitCanceller {
    /// A canceller on the service's bus connection.
    #[must_use]
    pub fn new(bus: Connection, handle: tokio::runtime::Handle) -> Arc<Self> {
        Arc::new(PolkitCanceller {
            bus,
            handle,
            coord: Mutex::new(Coord {
                inflight: HashMap::new(),
                pre: HashSet::new(),
                order: VecDeque::new(),
            }),
        })
    }

    fn lock_coord(&self) -> std::sync::MutexGuard<'_, Coord> {
        self.coord
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Register a check as in-flight, unless it was already cancelled
    /// pre-dispatch. Returns its abort `Notify`, or `None` if cancelled.
    fn register(&self, id: &str) -> Option<Arc<Notify>> {
        let mut c = self.lock_coord();
        if c.pre.remove(id) {
            return None;
        }
        let n = Arc::new(Notify::new());
        c.inflight.insert(id.to_string(), n.clone());
        Some(n)
    }

    async fn check(&self, req: &AuthRequest<'_>) -> Result<bool, String> {
        let (sender, message, id) = (req.sender, req.message, req.cancellation_id);
        let name: OwnedValue = Value::new(sender.to_string())
            .try_into()
            .map_err(|e| format!("{e}"))?;
        let mut subject_details = HashMap::new();
        subject_details.insert("name".to_string(), name);
        let subject = Subject {
            kind: "system-bus-name".to_string(),
            details: subject_details,
        };

        let details = check_details(message);

        let reply = self
            .bus
            .call_method(
                Some(AUTHORITY_DEST),
                AUTHORITY_PATH,
                Some(AUTHORITY_IFACE),
                "CheckAuthorization",
                &(
                    subject,
                    action_id(req.action),
                    details,
                    ALLOW_USER_INTERACTION,
                    id,
                ),
            )
            .await
            .map_err(|e| format!("polkit CheckAuthorization: {e}"))?;
        let result: AuthzResult = reply.body().deserialize().map_err(|e| format!("{e}"))?;
        Ok(result.is_authorized)
    }

    /// Run a bounded, cancellable check for the request's cancellation id, using
    /// the request's remaining-lease deadline. Blocks the calling
    /// (`spawn_blocking`) thread until the result, the deadline, or a cancel. The
    /// abort `Notify` is armed under the lock BEFORE dispatch, so a cancel that
    /// arrives at any point from registration onward aborts the check rather
    /// than letting it run to the deadline (reviewer #2).
    fn authorize_blocking(&self, req: &AuthRequest<'_>) -> Result<bool, String> {
        let id = req.cancellation_id;
        let Some(notify) = self.register(id) else {
            return Err("authorization cancelled".into());
        };
        let _guard = InflightGuard {
            canceller: self,
            id: id.to_string(),
        };
        self.handle.block_on(async {
            tokio::select! {
                biased;
                () = notify.notified() => Err("authorization cancelled".into()),
                r = tokio::time::timeout(req.deadline, self.check(req)) => {
                    match r {
                        Ok(inner) => inner,
                        Err(_timeout) => {
                            self.spawn_cancel(id.to_string());
                            Err("authorization timed out".into())
                        }
                    }
                }
            }
        })
        // _guard drops here, retiring the completed id from `inflight`.
    }

    /// Cancel a specific check id. If the check is in flight, fire its abort
    /// signal and tell polkit; if it has not registered yet, remember the
    /// cancellation (bounded, oldest-evicted) so it aborts on registration. A
    /// post-completion id (no registration, already retired) is remembered only
    /// briefly and evicted — callers skip this for a check already returned.
    pub fn cancel_id(&self, id: &str) {
        let in_flight = {
            let mut c = self.lock_coord();
            if let Some(n) = c.inflight.get(id).cloned() {
                n.notify_one();
                true
            } else {
                if !c.pre.contains(id) {
                    if c.order.len() >= MAX_CANCELLED_IDS {
                        if let Some(old) = c.order.pop_front() {
                            c.pre.remove(&old);
                        }
                    }
                    c.pre.insert(id.to_string());
                    c.order.push_back(id.to_string());
                }
                false
            }
        };
        // Tell polkit regardless (harmless if it never registered the id).
        let _ = in_flight;
        self.spawn_cancel(id.to_string());
    }

    fn spawn_cancel(&self, id: String) {
        let bus = self.bus.clone();
        self.handle.spawn(async move {
            let _ = bus
                .call_method(
                    Some(AUTHORITY_DEST),
                    AUTHORITY_PATH,
                    Some(AUTHORITY_IFACE),
                    "CancelCheckAuthorization",
                    &(id,),
                )
                .await;
        });
    }
}

/// The production [`Authenticator`]: polkit `AUTH_SELF` for the caller.
pub struct PolkitAuthenticator {
    canceller: Arc<PolkitCanceller>,
}

impl PolkitAuthenticator {
    /// An authenticator sharing `canceller` with the invalidation hook.
    pub fn new(canceller: Arc<PolkitCanceller>) -> Self {
        PolkitAuthenticator { canceller }
    }
}

impl Authenticator for PolkitAuthenticator {
    fn authorize(&self, req: AuthRequest<'_>) -> Result<bool, String> {
        self.canceller.authorize_blocking(&req)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Type;

    #[test]
    fn subject_and_result_match_polkit_signatures() {
        // polkit Subject is (sa{sv}); AuthorizationResult is (bba{ss}).
        assert_eq!(Subject::SIGNATURE.to_string(), "(sa{sv})");
        assert_eq!(AuthzResult::SIGNATURE.to_string(), "(bba{ss})");
    }

    #[test]
    fn purge_is_checked_against_its_own_action() {
        assert_eq!(
            action_id(AuthAction::Authorize),
            "io.github.laytonf.relaunch.authorize"
        );
        assert_eq!(
            action_id(AuthAction::Purge),
            "io.github.laytonf.relaunch.purge"
        );
    }
}

/// The details of a `CheckAuthorization`: the message polkit shows in place of
/// the action's fixed text (honoured because relaunchd runs as root).
fn check_details(message: &str) -> HashMap<&str, &str> {
    HashMap::from([("polkit.message", message)])
}

#[cfg(test)]
mod check_details_tests {
    #[test]
    fn the_dialog_is_given_the_computed_message() {
        let d = super::check_details("Relaunch 0000-1111-2222-3333: opens 1 app at login");
        assert_eq!(d.len(), 1);
        assert_eq!(
            d.get("polkit.message"),
            Some(&"Relaunch 0000-1111-2222-3333: opens 1 app at login")
        );
    }
}
