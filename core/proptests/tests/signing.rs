//! Ed25519 signatures over the signed document (relaunch-core) and the
//! anchor's SHA-256-bound launcher check (relaunch-anchor).
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]

mod common;

use common::{argv_word, cases, launcher_text, signed_config};
use ed25519_dalek::SigningKey;
use proptest::prelude::*;
use relaunch_anchor::{decide, Spawn};
use relaunch_core::{
    canonical_bytes, parse_and_verify, sign, signing_key_from_seed, to_config_file, verify,
    SignedConfig,
};
use relaunch_desktop::canonical_exec_string;
use sha2::{Digest, Sha256};

fn signed_file(key: &SigningKey, cfg: &SignedConfig) -> Vec<u8> {
    serde_json::to_vec(&to_config_file(cfg, &sign(key, cfg), vec![])).unwrap()
}

/// One field of the document changed.
fn tamper(cfg: &SignedConfig, which: usize) -> Option<SignedConfig> {
    let mut t = cfg.clone();
    match which % 8 {
        0 => t.uid = t.uid.wrapping_add(1),
        1 => t.user.push('x'),
        2 => t.gen = t.gen.wrapping_add(1),
        3 => t.pre_launch_ms ^= 1,
        4 => t.post_launch_ms ^= 1,
        5 => t.entries.first_mut()?.enabled ^= true,
        6 => t.entries.last_mut()?.exec.push(' '),
        _ => {
            if t.entries.is_empty() {
                return None;
            }
            t.entries.remove(which % t.entries.len());
        }
    }
    Some(t)
}

proptest! {
    #![proptest_config(cases(48))]

    #[test]
    fn a_generated_document_is_valid(cfg in signed_config()) {
        prop_assert_eq!(cfg.validate(), Ok(()));
    }

    #[test]
    fn a_repeated_pin_is_refused(
        cfg in signed_config().prop_filter("has an entry", |c| !c.entries.is_empty()),
        at in any::<prop::sample::Index>(),
    ) {
        let mut t = cfg.clone();
        let mut dup = t.entries[at.index(t.entries.len())].clone();
        dup.enabled ^= true;
        t.entries.push(dup);
        t.sort_entries();
        prop_assert!(t.validate().is_err());
    }

    #[test]
    fn a_signed_document_always_verifies(seed in any::<[u8; 32]>(), cfg in signed_config()) {
        let key = signing_key_from_seed(&seed);
        let file = signed_file(&key, &cfg);
        let got = parse_and_verify(&file, &key.verifying_key(), cfg.uid, &cfg.user, cfg.gen);
        prop_assert_eq!(got.unwrap(), cfg);
    }

    #[test]
    fn a_changed_byte_never_yields_a_different_document(
        seed in any::<[u8; 32]>(),
        cfg in signed_config(),
        at in any::<prop::sample::Index>(),
        to in any::<u8>(),
    ) {
        let key = signing_key_from_seed(&seed);
        let mut file = signed_file(&key, &cfg);
        let i = at.index(file.len());
        prop_assume!(file[i] != to);
        file[i] = to;
        // Accepted only if the edit left the document itself unchanged.
        if let Ok(got) = parse_and_verify(&file, &key.verifying_key(), cfg.uid, &cfg.user, cfg.gen) {
            prop_assert_eq!(got, cfg);
        }
    }

    #[test]
    fn a_changed_signature_bit_is_refused(
        seed in any::<[u8; 32]>(),
        cfg in signed_config(),
        bit in 0usize..512,
    ) {
        let key = signing_key_from_seed(&seed);
        let mut sig = sign(&key, &cfg);
        sig[bit / 8] ^= 1 << (bit % 8);
        prop_assert!(!verify(&key.verifying_key(), &cfg, &sig));
    }

    #[test]
    fn a_changed_field_is_refused(
        seed in any::<[u8; 32]>(),
        cfg in signed_config(),
        which in any::<usize>(),
    ) {
        let Some(t) = tamper(&cfg, which) else { return Ok(()) };
        let key = signing_key_from_seed(&seed);
        prop_assert_ne!(canonical_bytes(&t), canonical_bytes(&cfg));
        prop_assert!(!verify(&key.verifying_key(), &t, &sign(&key, &cfg)));
    }

    #[test]
    fn another_key_or_identity_is_refused(
        seed in any::<[u8; 32]>(),
        other in any::<[u8; 32]>(),
        cfg in signed_config(),
        which in 0u8..4,
    ) {
        prop_assume!(seed != other);
        let key = signing_key_from_seed(&seed);
        let file = signed_file(&key, &cfg);
        let vk = signing_key_from_seed(&other).verifying_key();
        let good = key.verifying_key();
        let user2 = format!("{}x", cfg.user);
        let got = match which {
            0 => parse_and_verify(&file, &vk, cfg.uid, &cfg.user, cfg.gen),
            1 => parse_and_verify(&file, &good, cfg.uid.wrapping_add(1), &cfg.user, cfg.gen),
            2 => parse_and_verify(&file, &good, cfg.uid, &user2, cfg.gen),
            _ => parse_and_verify(&file, &good, cfg.uid, &cfg.user, cfg.gen.wrapping_add(1)),
        };
        prop_assert!(got.is_err());
    }

    #[test]
    fn any_bytes_are_refused_without_panicking(
        seed in any::<[u8; 32]>(),
        bytes in prop::collection::vec(any::<u8>(), 0..512),
    ) {
        let vk = signing_key_from_seed(&seed).verifying_key();
        prop_assert!(parse_and_verify(&bytes, &vk, 1000, "u", 1).is_err());
    }
}

/// A program word `uwsm-app` would not read as a desktop entry.
fn program_word() -> impl Strategy<Value = String> {
    argv_word(12).prop_filter("not a desktop entry", |p| {
        !p.ends_with(".desktop") && !p.contains(".desktop:")
    })
}

fn launcher_case() -> impl Strategy<Value = (Vec<String>, Option<String>)> {
    (
        (program_word(), prop::collection::vec(argv_word(12), 0..4)),
        proptest::option::of("/[A-Za-z0-9_./-]{0,24}[A-Za-z0-9_]"),
    )
        .prop_map(|((p, rest), cwd)| {
            let mut argv = vec![p];
            argv.extend(rest);
            (argv, cwd)
        })
}

proptest! {
    #![proptest_config(cases(96))]

    #[test]
    fn the_approved_launcher_is_run_as_approved(
        (argv, cwd) in launcher_case(),
        id in any::<u64>(),
    ) {
        let text = launcher_text(&argv, cwd.as_deref());
        let mut e = common_entry(id);
        e.exec = canonical_exec_string(&argv);
        e.cwd.clone_from(&cwd);
        e.launcher.sha256 = hex::encode(Sha256::digest(text.as_bytes()));
        prop_assert_eq!(decide(&e, text.as_bytes()), Ok(Spawn { argv, cwd }));
    }

    #[test]
    fn a_launcher_with_any_changed_byte_is_refused(
        (argv, cwd) in launcher_case(),
        id in any::<u64>(),
        at in any::<prop::sample::Index>(),
        to in any::<u8>(),
    ) {
        let text = launcher_text(&argv, cwd.as_deref());
        let mut e = common_entry(id);
        e.exec = canonical_exec_string(&argv);
        e.cwd.clone_from(&cwd);
        e.launcher.sha256 = hex::encode(Sha256::digest(text.as_bytes()));
        let mut bytes = text.into_bytes();
        let i = at.index(bytes.len());
        prop_assume!(bytes[i] != to);
        bytes[i] = to;
        prop_assert_eq!(decide(&e, &bytes), Err("launcher-changed".to_string()));
    }

    #[test]
    fn a_launcher_whose_exec_or_path_differs_from_the_signed_one_is_refused(
        (argv, cwd) in launcher_case(),
        (argv2, cwd2) in launcher_case(),
        id in any::<u64>(),
    ) {
        prop_assume!(argv != argv2 || cwd != cwd2);
        let text = launcher_text(&argv2, cwd2.as_deref());
        let mut e = common_entry(id);
        e.exec = canonical_exec_string(&argv);
        e.cwd = cwd;
        e.launcher.sha256 = hex::encode(Sha256::digest(text.as_bytes()));
        prop_assert_eq!(decide(&e, text.as_bytes()), Err("launcher-changed".to_string()));
    }
}

fn common_entry(id: u64) -> relaunch_core::Entry {
    use relaunch_core::{Entry, ExecSource, Launcher, Provenance};
    let class = common::pin(id);
    Entry {
        launcher: Launcher {
            path: format!("/home/u/.config/omarchy-relaunch/launchers/{class}.desktop"),
            sha256: String::new(),
        },
        class,
        window_class: "App".into(),
        workspace: 1,
        float: None,
        label: String::new(),
        exec: String::new(),
        exec_source: ExecSource::DesktopFile,
        provenance: Provenance::None,
        cwd: None,
        enabled: true,
    }
}
