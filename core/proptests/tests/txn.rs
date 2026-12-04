//! relaunchd's transaction lifecycle over random operation sequences, checked
//! against a model: Prepare, Authorize, Reduce, Purge, a client disconnecting
//! and the clock moving, from several connections of one user.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test code"
)]

mod common;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use common::{cases, pin, TmpDir};
use ed25519_dalek::VerifyingKey;
use proptest::prelude::*;
use relaunch_core::{parse_and_verify, Entry, ExecSource, Launcher, Provenance, SignedConfig};
use relaunchd::{
    AuthRequest, Authenticator, Clock, Engine, EngineError, Proposal, ReduceOp, Store,
};

const UID: u32 = 1000;
const USER: &str = "pbt";
const TTL: u64 = 60;
const POOL: u64 = 5;
const SENDERS: [&str; 3] = [":1.1", ":1.2", ":1.3"];

#[derive(Clone)]
struct TestClock(Arc<AtomicU64>);
impl Clock for TestClock {
    fn now_secs(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// Something to run while a credential check is open.
type During = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Answers every credential check with whatever the next operation chose,
/// after running what that operation does while the check is open.
#[derive(Clone)]
struct TestAuth {
    answer: Arc<AtomicBool>,
    during: During,
}
impl Authenticator for TestAuth {
    fn authorize(&self, _req: AuthRequest<'_>) -> Result<bool, String> {
        let during = self.during.lock().unwrap().take();
        if let Some(f) = during {
            f();
        }
        Ok(self.answer.load(Ordering::SeqCst))
    }
}

fn pool_entry(i: u64, enabled: bool, ws: u32) -> Entry {
    let class = pin(i);
    Entry {
        launcher: Launcher {
            path: format!("/home/{USER}/.config/omarchy-relaunch/launchers/{class}.desktop"),
            sha256: format!("{i:064x}"),
        },
        class,
        window_class: format!("App{i}"),
        workspace: ws,
        float: None,
        label: String::new(),
        exec: format!("app-{i}"),
        exec_source: ExecSource::OverridesTable,
        provenance: Provenance::None,
        cwd: None,
        enabled,
    }
}

#[derive(Debug, Clone)]
enum BaseChoice {
    Current,
    Older(prop::sample::Index),
    Garbage,
}

#[derive(Debug, Clone)]
enum Op {
    Prepare {
        s: usize,
        rows: Vec<(u64, bool, u32)>,
        post: u32,
        base: BaseChoice,
    },
    Authorize {
        s: usize,
        /// `None` names the latest transaction; otherwise any issued one.
        txn: Option<prop::sample::Index>,
        allow: bool,
        /// A removal (sender, drop, which listed app) made while the check
        /// is open.
        during: Option<(usize, bool, prop::sample::Index)>,
    },
    Reduce {
        s: usize,
        drop: bool,
        class: u64,
        base: BaseChoice,
    },
    Purge {
        s: usize,
        allow: bool,
    },
    Disconnect {
        s: usize,
    },
    Tick {
        secs: u64,
    },
}

fn base_choice() -> impl Strategy<Value = BaseChoice> {
    prop_oneof![
        4 => Just(BaseChoice::Current),
        1 => any::<prop::sample::Index>().prop_map(BaseChoice::Older),
        1 => Just(BaseChoice::Garbage),
    ]
}

fn op() -> impl Strategy<Value = Op> {
    let s = 0..SENDERS.len();
    prop_oneof![
        4 => (
            s.clone(),
            prop::collection::btree_map(0..POOL, (any::<bool>(), 1u32..4), 0..4),
            prop::sample::select(vec![0u32, 500]),
            base_choice(),
        )
            .prop_map(|(s, rows, post, base)| Op::Prepare {
                s,
                rows: rows.into_iter().map(|(i, (en, ws))| (i, en, ws)).collect(),
                post,
                base,
            }),
        4 => (
            s.clone(),
            prop::option::weighted(0.3, any::<prop::sample::Index>()),
            prop::bool::weighted(0.8),
            prop::option::weighted(0.3, (s.clone(), any::<bool>(), any::<prop::sample::Index>())),
        )
            .prop_map(|(s, txn, allow, during)| Op::Authorize { s, txn, allow, during }),
        3 => (s.clone(), any::<bool>(), 0..POOL, base_choice())
            .prop_map(|(s, drop, class, base)| Op::Reduce { s, drop, class, base }),
        1 => (s.clone(), prop::bool::weighted(0.7)).prop_map(|(s, allow)| Op::Purge { s, allow }),
        1 => s.prop_map(|s| Op::Disconnect { s }),
        1 => prop::sample::select(vec![1u64, 30, 59, 60, 61]).prop_map(|secs| Op::Tick { secs }),
    ]
}

/// A transaction Prepare opened.
#[derive(Clone, Debug)]
struct Txn {
    txid: [u8; 16],
    sender: usize,
    /// The model's commit count when it was prepared: any commit or purge
    /// since makes it stale.
    epoch: u64,
    created: u64,
    proposal: SignedConfig,
}

#[derive(Default)]
struct Model {
    /// The committed document, or `None` when not enrolled.
    committed: Option<SignedConfig>,
    /// The `config.json` of the committed document.
    current_json: Option<Vec<u8>>,
    /// Every `config.json` ever returned, for stale bases.
    history: Vec<Vec<u8>>,
    pending: Option<Txn>,
    /// Every txid ever issued, so Authorize can name old ones.
    issued: Vec<[u8; 16]>,
    epoch: u64,
    now: u64,
}

impl Model {
    fn live_pending(&self) -> Option<&Txn> {
        self.pending
            .as_ref()
            .filter(|t| self.now.saturating_sub(t.created) < TTL)
    }
    fn gen(&self) -> u64 {
        self.committed.as_ref().map_or(0, |c| c.gen)
    }
    fn base(&self, choice: &BaseChoice) -> Option<Vec<u8>> {
        match choice {
            BaseChoice::Current => self.current_json.clone(),
            BaseChoice::Older(i) if !self.history.is_empty() => {
                Some(self.history[i.index(self.history.len())].clone())
            }
            BaseChoice::Older(_) => None,
            BaseChoice::Garbage => Some(b"{\"v\":2}".to_vec()),
        }
    }
}

struct Harness {
    _dir: TmpDir,
    store: Store,
    clock: Arc<AtomicU64>,
    answer: Arc<AtomicBool>,
    during: During,
    eng: Arc<Engine<TestClock, TestAuth>>,
}

impl Harness {
    fn new() -> Self {
        let dir = TmpDir::new("txn");
        let clock = Arc::new(AtomicU64::new(1_000));
        let answer = Arc::new(AtomicBool::new(true));
        let during = During::default();
        let auth = TestAuth {
            answer: answer.clone(),
            during: during.clone(),
        };
        let eng =
            Engine::new(Store::new(dir.0.clone()), TestClock(clock.clone()), auth).with_ttl(TTL);
        Harness {
            store: Store::new(dir.0.clone()),
            _dir: dir,
            clock,
            answer,
            during,
            eng: Arc::new(eng),
        }
    }

    /// The committed document as the store's key and generation verify it.
    fn verify(&self, json: &[u8]) -> SignedConfig {
        let st = self.store.current(UID).unwrap().expect("enrolled");
        let mut pk = [0u8; 32];
        hex::decode_to_slice(&st.pubkey, &mut pk).unwrap();
        let vk = VerifyingKey::from_bytes(&pk).unwrap();
        parse_and_verify(json, &vk, UID, USER, st.gen).unwrap()
    }
}

/// A removal made during a credential check, and its result.
type MidReduce = (usize, bool, u64, Vec<u8>, Result<Vec<u8>, EngineError>);

fn reduce_op(drop: bool, class: u64) -> ReduceOp {
    if drop {
        ReduceOp::Drop(pin(class))
    } else {
        ReduceOp::Disable(pin(class))
    }
}

/// Check a Reduce's result against the model, then apply it.
fn apply_reduce(
    h: &Harness,
    m: &mut Model,
    s: usize,
    drop: bool,
    class: u64,
    base_json: &[u8],
    got: Result<Vec<u8>, EngineError>,
) -> Result<(), TestCaseError> {
    let class = pin(class);
    let target = m
        .committed
        .as_ref()
        .filter(|_| m.current_json.as_deref() == Some(base_json))
        .and_then(|c| c.entries.iter().find(|e| e.class == class));
    // A removal from the current list always goes through, whatever another
    // connection has pending.
    let applies = target.is_some_and(|e| drop || e.enabled);
    if !applies {
        prop_assert!(got.is_err(), "reduce should refuse");
        return Ok(());
    }
    let json = got.map_err(|e| TestCaseError::fail(format!("reduce: {e:?}")))?;
    let mut want = m.committed.clone().unwrap();
    want.gen += 1;
    if drop {
        want.entries.retain(|e| e.class != class);
    } else {
        want.entries
            .iter_mut()
            .find(|e| e.class == class)
            .unwrap()
            .enabled = false;
    }
    prop_assert_eq!(&h.verify(&json), &want);
    m.committed = Some(want);
    m.current_json = Some(json.clone());
    m.history.push(json);
    m.epoch += 1;
    // The caller's own pending change is withdrawn; another connection's
    // stays, to be refused as stale.
    if m.pending.as_ref().is_some_and(|t| t.sender == s) {
        m.pending = None;
    }
    Ok(())
}

/// Apply `op` to the engine and the model, asserting the engine did what the
/// model says, then the invariants that hold after every step.
#[allow(clippy::too_many_lines, reason = "one arm per operation")]
fn step(h: &Harness, m: &mut Model, op: &Op) -> Result<(), TestCaseError> {
    match op {
        Op::Tick { secs } => {
            m.now += secs;
            h.clock.store(1_000 + m.now, Ordering::SeqCst);
        }
        Op::Disconnect { s } => {
            h.eng.invalidate_sender(SENDERS[*s]);
            if m.pending.as_ref().is_some_and(|t| t.sender == *s) {
                m.pending = None;
            }
        }
        Op::Prepare {
            s,
            rows,
            post,
            base,
        } => {
            let entries = rows
                .iter()
                .map(|&(i, en, ws)| pool_entry(i, en, ws))
                .collect();
            let proposal = Proposal {
                pre_launch_ms: 0,
                post_launch_ms: *post,
                entries,
            };
            let base = m.base(base);
            let busy = m.live_pending().is_some();
            let got = h
                .eng
                .prepare(UID, USER, SENDERS[*s], base.as_deref(), proposal.clone());
            if busy {
                prop_assert!(matches!(got, Err(EngineError::Busy)), "{:?}", got.err());
                return Ok(());
            }
            let ok = got.map_err(|e| TestCaseError::fail(format!("prepare: {e:?}")))?;
            // A lapsed lease is dropped by the Prepare that finds it.
            m.pending = None;
            if let Some(txid) = ok.txid {
                let mut cfg =
                    SignedConfig::from_proposal(UID, USER, m.gen() + 1, proposal).unwrap();
                cfg.sort_entries();
                m.issued.push(txid);
                m.pending = Some(Txn {
                    txid,
                    sender: *s,
                    epoch: m.epoch,
                    created: m.now,
                    proposal: cfg,
                });
            }
        }
        Op::Authorize {
            s,
            txn,
            allow,
            during,
        } => {
            if m.issued.is_empty() {
                return Ok(());
            }
            let txid = match txn {
                Some(i) => m.issued[i.index(m.issued.len())],
                None => *m.issued.last().unwrap(),
            };
            h.answer.store(*allow, Ordering::SeqCst);
            let mid: Arc<Mutex<Option<MidReduce>>> = Arc::default();
            if let Some((rs, drop, which)) = *during {
                let listed: Vec<u64> = m.committed.as_ref().map_or(vec![], |c| {
                    c.entries
                        .iter()
                        .filter_map(|e| (0..POOL).find(|&i| pin(i) == e.class))
                        .collect()
                });
                let class = if listed.is_empty() {
                    0
                } else {
                    listed[which.index(listed.len())]
                };
                let eng = Arc::downgrade(&h.eng);
                let base = m.current_json.clone().unwrap_or_default();
                let out = mid.clone();
                *h.during.lock().unwrap() = Some(Box::new(move || {
                    let eng = eng.upgrade().unwrap();
                    let got = eng.reduce(UID, USER, SENDERS[rs], &base, &[reduce_op(drop, class)]);
                    *out.lock().unwrap() = Some((rs, drop, class, base, got));
                }));
            }
            let got = h.eng.authorize(UID, SENDERS[*s], &txid);
            h.during.lock().unwrap().take();
            let mid = mid.lock().unwrap().take();
            let challenged = m.pending.as_ref().is_some_and(|t| {
                t.txid == txid
                    && m.now.saturating_sub(t.created) < TTL
                    && t.sender == *s
                    && t.epoch == m.epoch
            });
            prop_assert_eq!(mid.is_some(), challenged && during.is_some());
            let epoch_before = m.epoch;
            let before = m.pending.clone().filter(|t| t.txid == txid);
            if let Some((rs, drop, class, base, r)) = mid {
                apply_reduce(h, m, rs, drop, class, &base, r)?;
            }
            let Some(t) = before else {
                prop_assert!(
                    matches!(got, Err(EngineError::NoSuchTransaction)),
                    "{:?}",
                    got.map(|_| ())
                );
                return Ok(());
            };
            if m.now.saturating_sub(t.created) >= TTL {
                prop_assert!(
                    matches!(got, Err(EngineError::Stale)),
                    "{:?}",
                    got.map(|_| ())
                );
                m.pending = None;
            } else if t.sender != *s {
                prop_assert!(
                    matches!(got, Err(EngineError::WrongSender)),
                    "{:?}",
                    got.map(|_| ())
                );
            } else if t.epoch != epoch_before {
                prop_assert!(
                    matches!(got, Err(EngineError::Stale)),
                    "{:?}",
                    got.map(|_| ())
                );
                m.pending = None;
            } else if !allow {
                prop_assert!(
                    matches!(got, Err(EngineError::AuthDenied)),
                    "{:?}",
                    got.map(|_| ())
                );
                m.pending = None;
            } else if m.epoch != epoch_before || m.pending.is_none() {
                // A removal landed during the check: the change it approved is
                // stale, and is never signed over the new list.
                prop_assert!(
                    matches!(got, Err(EngineError::Stale)),
                    "{:?}",
                    got.map(|_| ())
                );
                m.pending = None;
            } else {
                let json = got.map_err(|e| TestCaseError::fail(format!("authorize: {e:?}")))?;
                // What was prepared is exactly what is signed: nothing else's
                // change is folded in, and nothing is lost.
                prop_assert_eq!(&h.verify(&json), &t.proposal);
                m.committed = Some(t.proposal);
                m.current_json = Some(json.clone());
                m.history.push(json);
                m.pending = None;
                m.epoch += 1;
            }
        }
        Op::Reduce {
            s,
            drop,
            class,
            base,
        } => {
            let base_json = m.base(base).unwrap_or_default();
            let got = h.eng.reduce(
                UID,
                USER,
                SENDERS[*s],
                &base_json,
                &[reduce_op(*drop, *class)],
            );
            apply_reduce(h, m, *s, *drop, *class, &base_json, got)?;
        }
        Op::Purge { s, allow } => {
            h.answer.store(*allow, Ordering::SeqCst);
            let got = h.eng.purge(UID, SENDERS[*s]);
            if *allow {
                prop_assert!(got.is_ok(), "{:?}", got);
                m.committed = None;
                m.current_json = None;
                m.pending = None;
                m.epoch += 1;
            } else {
                prop_assert!(matches!(got, Err(EngineError::AuthDenied)), "{:?}", got);
            }
        }
    }

    // Invariants after every step.
    let live = m.live_pending().is_some();
    prop_assert_eq!(h.eng.has_pending(UID), live);
    prop_assert_eq!(h.eng.any_pending(), live);
    match (&m.committed, h.store.current(UID).unwrap()) {
        (None, None) => {}
        (Some(c), Some(st)) => {
            prop_assert_eq!(st.gen, c.gen);
            let json = m.current_json.as_ref().unwrap();
            prop_assert_eq!(&h.verify(json), c);
        }
        (c, st) => prop_assert!(false, "model {:?} vs store {:?}", c.is_some(), st.is_some()),
    }
    Ok(())
}

proptest! {
    #![proptest_config(cases(32))]

    #[test]
    fn the_lifecycle_matches_the_model(ops in prop::collection::vec(op(), 1..40)) {
        let h = Harness::new();
        let mut m = Model::default();
        let mut gens = Vec::new();
        for op in &ops {
            step(&h, &mut m, op)?;
            gens.push(m.gen());
        }
        // The generation only moves forward, one per commit, until a purge.
        for w in gens.windows(2) {
            prop_assert!(w[1] == w[0] || w[1] == w[0] + 1 || w[1] == 0, "{:?}", gens);
        }
    }
}

proptest! {
    #![proptest_config(cases(128))]

    /// The polkit dialog's line: the check code first, bounded, printable
    /// ASCII, and nothing polkit or an agent would expand or read as markup.
    #[test]
    fn the_credential_prompt_is_one_bounded_safe_line(
        base in common::signed_config(),
        proposal in common::signed_config(),
    ) {
        let code = relaunchd::txn::check_code(&relaunchd::txn::digest_of(&proposal));
        let d = relaunchd::diff::compute(&base, &proposal, &code).unwrap();
        prop_assert!(d.prompt.len() <= relaunchd::diff::MAX_PROMPT_BYTES, "{}", d.prompt);
        let head = format!("Relaunch {code}: ");
        prop_assert!(d.prompt.starts_with(&head), "{}", d.prompt);
        prop_assert!(d.prompt.chars().all(|c| matches!(c, ' '..='~')), "{:?}", d.prompt);
        prop_assert!(!d.prompt.contains(['$', '<', '&']), "{}", d.prompt);
        // An app that will run a program it did not run before always shows one.
        let before: std::collections::BTreeMap<_, _> =
            base.entries.iter().map(|e| (e.class.clone(), e)).collect();
        let new_program = proposal.entries.iter().any(|e| {
            e.enabled
                && before
                    .get(&e.class)
                    .is_none_or(|b| !b.enabled || b.exec != e.exec)
        });
        prop_assert_eq!(d.prompt.contains(" (command: \""), new_program, "{}", d.prompt);
    }

    /// Two documents that would sign different bytes never show the same code.
    #[test]
    fn different_signed_bytes_show_different_codes(
        a in common::signed_config(),
        b in common::signed_config(),
    ) {
        let code = |c| relaunchd::txn::check_code(&relaunchd::txn::digest_of(c));
        let differ = relaunch_core::canonical_bytes(&a) != relaunch_core::canonical_bytes(&b);
        prop_assert_eq!(code(&a) != code(&b), differ);
    }

    /// Changing any one signed field changes the code.
    #[test]
    fn one_changed_field_changes_the_code(a in common::signed_config(), field in 0usize..8) {
        let code = |c| relaunchd::txn::check_code(&relaunchd::txn::digest_of(c));
        let mut b = a.clone();
        match (field, b.entries.first_mut()) {
            (0, _) => b.gen ^= 1,
            (1, _) => b.pre_launch_ms ^= 1,
            (2, _) => b.post_launch_ms ^= 1,
            (3, _) => b.user.push('x'),
            (4, Some(e)) => e.exec.push('x'),
            (5, Some(e)) => e.label.push('x'),
            (6, Some(e)) => e.enabled = !e.enabled,
            (_, Some(e)) => e.workspace ^= 1,
            (_, None) => b.uid ^= 1,
        }
        prop_assert_ne!(code(&a), code(&b));
    }
}

proptest! {
    #![proptest_config(cases(32))]

    /// The lost-change race: while one connection's credential check is
    /// open, another removes an app. The approved change is refused as
    /// stale, and the removal is what stays signed.
    #[test]
    fn a_removal_during_a_check_makes_the_approved_change_stale(
        listed in prop::collection::btree_set(0..POOL, 1..=POOL as usize),
        change in prop::collection::btree_map(0..POOL, any::<bool>(), 0..4),
        drop in any::<bool>(),
        which in any::<prop::sample::Index>(),
        same_sender in any::<bool>(),
    ) {
        let h = Harness::new();
        let mut m = Model::default();
        let enroll = Op::Prepare {
            s: 0,
            rows: listed.iter().map(|&i| (i, true, 1)).collect(),
            post: 0,
            base: BaseChoice::Current,
        };
        step(&h, &mut m, &enroll)?;
        step(&h, &mut m, &Op::Authorize { s: 0, txn: None, allow: true, during: None })?;
        let proposal = Op::Prepare {
            s: 1,
            rows: change.iter().map(|(&i, &en)| (i, en, 2)).collect(),
            post: 0,
            base: BaseChoice::Current,
        };
        step(&h, &mut m, &proposal)?;
        prop_assume!(m.live_pending().is_some());
        let gen = m.gen();
        let remover = if same_sender { 1 } else { 2 };
        let auth = Op::Authorize { s: 1, txn: None, allow: true, during: Some((remover, drop, which)) };
        step(&h, &mut m, &auth)?;
        // The removal went through, and nothing was signed over it.
        prop_assert_eq!(m.gen(), gen + 1);
        prop_assert!(m.pending.is_none());
    }
}
