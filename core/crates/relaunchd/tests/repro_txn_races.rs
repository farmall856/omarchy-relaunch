//! relaunchd's side of the two interleavings TLA Model 1 found reachable
//! (relauncher-design-archive/tla/RelaunchTxn.tla).
//!
//! Lead A: relaunchd treats a base older than its head as empty, by design.
//! It stores no list and cannot tell an old signed list from a planted one.
//! The engine refuses an edit on a stale base and the panel waits for each
//! install, so only a crash between commit and install leaves one; Restore
//! then signs the list on disk forward, its review showing every pin added.
//! Lead B is relaunchd working as designed: it signs when polkit answers and
//! cannot know the helper is about to go. It is why relaunchctl and the panel
//! must always report and install a signed list once Authorize was sent.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code: a failed unwrap/index is a failed assertion"
)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use ed25519_dalek::VerifyingKey;
use relaunch_core::{parse_and_verify, Entry, ExecSource, Launcher, Provenance};
use relaunchd::{Authenticator, Clock, Engine, Proposal, Store};

struct TmpDir(PathBuf);
impl TmpDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("relaunchd-repro-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TmpDir(p)
    }
}
impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
struct FixedClock(Arc<AtomicU64>);
impl Clock for FixedClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

struct Allow;
impl Authenticator for Allow {
    fn authorize(&self, _req: relaunchd::AuthRequest<'_>) -> Result<bool, String> {
        Ok(true)
    }
}

const UID: u32 = 1000;
const USER: &str = "u";
const SENDER: &str = ":1.1";

fn pin(name: &str) -> String {
    format!("relauncher-{name:0>16}")
}

fn entry(name: &str) -> Entry {
    Entry {
        class: pin(name),
        window_class: name.to_string(),
        workspace: 1,
        float: None,
        label: String::new(),
        exec: format!("run-{name}"),
        exec_source: ExecSource::OverridesTable,
        provenance: Provenance::None,
        launcher: Launcher {
            path: format!(
                "/home/u/.config/omarchy-relaunch/launchers/{}.desktop",
                pin(name)
            ),
            sha256: "ab".repeat(32),
        },
        cwd: None,
        enabled: true,
    }
}

fn proposal(names: &[&str]) -> Proposal {
    Proposal {
        pre_launch_ms: 0,
        post_launch_ms: 500,
        entries: names.iter().map(|n| entry(n)).collect(),
    }
}

fn engine(dir: &TmpDir) -> Engine<FixedClock, Allow> {
    Engine::new(
        Store::new(dir.0.clone()),
        FixedClock(Arc::new(AtomicU64::new(0))),
        Allow,
    )
}

/// One expanding change, end to end: prepare on `base`, authorize, return the
/// signed config.json relaunchd hands back.
fn commit(
    eng: &Engine<FixedClock, Allow>,
    base: Option<&[u8]>,
    names: &[&str],
) -> (Vec<u8>, String) {
    let p = eng
        .prepare(UID, USER, SENDER, base, proposal(names))
        .unwrap();
    let doc = eng.authorize(UID, SENDER, &p.txid.unwrap()).unwrap();
    (doc, p.rendered_diff)
}

fn committed_gen(dir: &TmpDir) -> u64 {
    Store::new(dir.0.clone()).current(UID).unwrap().unwrap().gen
}

/// What the anchor does at login with the installed config.json.
fn anchor_accepts(dir: &TmpDir, installed: &[u8]) -> bool {
    let st = Store::new(dir.0.clone()).current(UID).unwrap().unwrap();
    let mut pk = [0u8; 32];
    hex::decode_to_slice(&st.pubkey, &mut pk).unwrap();
    let vk = VerifyingKey::from_bytes(&pk).unwrap();
    parse_and_verify(installed, &vk, UID, USER, st.gen).is_ok()
}

/// Lead A, relaunchd's side: given a proposal built on a config.json one
/// generation behind, relaunchd diffs against an empty list, shows only
/// additions, and signs what it was given. Nothing above it may send one
/// unless the user asked to restore that list.
#[test]
fn lead_a_a_proposal_on_a_stale_base_drops_a_committed_pin_unseen() {
    let dir = TmpDir::new("lead-a");
    let eng = engine(&dir);
    let (installed, _) = commit(&eng, None, &["a"]); // gen 1, installed

    // Attempt 1 adds b: relaunchd commits gen 2. install-signed has not run.
    let (_gen2_not_installed, _) = commit(&eng, Some(&installed), &["a", "b"]);
    assert_eq!(committed_gen(&dir), 2);

    // Attempt 2 adds c on the config.json still on disk (gen 1).
    let (gen3, diff) = commit(&eng, Some(&installed), &["a", "c"]);

    assert!(diff.contains(&format!("+ class=\"{}\"", pin("c"))));
    assert!(
        diff.contains(&format!("+ class=\"{}\"", pin("a"))),
        "a stale base is shown as all-new"
    );
    assert!(!diff.contains(&pin("b")), "the review never mentions b");
    assert!(anchor_accepts(&dir, &gen3));
    let text = String::from_utf8(gen3).unwrap();
    assert!(
        !text.contains(&pin("b")),
        "b was committed at gen 2 and is gone at gen 3"
    );
}

/// Lead B, relaunchd's side. The helper withdraws after polkit has answered
/// (Escape/close: SIGTERM), so the signed document it would have emitted is
/// dropped. relaunchd has already advanced the generation; the disconnect
/// that follows finds nothing to invalidate. The installed config.json is
/// now one generation behind and the anchor refuses it at login.
#[test]
fn lead_b_a_withdrawal_after_polkit_answers_leaves_an_unbootable_list() {
    let dir = TmpDir::new("lead-b");
    let eng = engine(&dir);
    let (installed, _) = commit(&eng, None, &["a"]); // gen 1
    assert!(anchor_accepts(&dir, &installed));

    let (_dropped_by_the_cancelled_helper, _) = commit(&eng, Some(&installed), &["a", "b"]);
    eng.invalidate_sender(SENDER); // the disconnect arrives: too late
    assert!(!eng.has_pending(UID));

    assert_eq!(committed_gen(&dir), 2);
    assert!(
        !anchor_accepts(&dir, &installed),
        "next login: unverified, nothing launches"
    );
}

/// Restore after a crash between commit and install: the list on disk is
/// proposed again on itself, signed forward as a new generation the anchor
/// accepts, with every pin shown as added. Only the lost change is gone.
#[test]
fn restore_signs_the_installed_list_forward() {
    let dir = TmpDir::new("restore");
    let eng = engine(&dir);
    let (installed, _) = commit(&eng, None, &["a", "b"]); // gen 1, installed
    let (_lost_in_the_crash, _) = commit(&eng, Some(&installed), &["a", "b", "c"]);
    assert!(!anchor_accepts(&dir, &installed));

    let (restored, diff) = commit(&eng, Some(&installed), &["a", "b"]);
    assert_eq!(committed_gen(&dir), 3);
    assert!(anchor_accepts(&dir, &restored));
    for n in ["a", "b"] {
        assert!(
            diff.contains(&format!("+ class=\"{}\"", pin(n))),
            "{n} shown as added"
        );
    }
    assert!(!String::from_utf8(restored).unwrap().contains(&pin("c")));
}
