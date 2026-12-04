//! Input at the process and filesystem boundaries: relaunchctl's frames and
//! requests, relaunch-sys's path handling, relaunchd's review escaping and the
//! engine's argv. Hostile names, unicode, empty strings and long paths are
//! refused or handled, never a panic.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]

mod common;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};

use common::{cases, hostile_string, TmpDir};
use proptest::prelude::*;
use relaunch_core::{bounded_message, MAX_PUBLIC_ERROR};
use relaunchctl::frame::{read_frame, Frame};
use relaunchctl::protocol::{parse_decision, parse_prepare, parse_reduce, Event, ReduceKind};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

/// A path segment: a hostile name, `.`/`..`, or one too long for the kernel.
fn segment() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => hostile_string(12).prop_map(|s| s.replace(['/', '\0'], "")),
        1 => Just(".".to_string()),
        1 => Just("..".to_string()),
        1 => Just(String::new()),
        1 => Just("x".repeat(300)),
    ]
}

fn relative_path() -> impl Strategy<Value = String> {
    prop::collection::vec(segment(), 0..6).prop_map(|v| v.join("/"))
}

/// Every file and directory under `root`.
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let p = e.path();
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    stack.push(p.clone());
                }
                out.push(p);
            }
        }
    }
    out
}

proptest! {
    #![proptest_config(cases(256))]

    #[test]
    fn any_request_frame_is_parsed_or_refused_without_panicking(
        bytes in prop::collection::vec(any::<u8>(), 0..256),
        text in hostile_string(120),
    ) {
        for b in [bytes.as_slice(), text.as_bytes()] {
            let _ = parse_prepare(b);
            let _ = parse_decision(b);
            let _ = parse_reduce(b);
        }
    }

    #[test]
    fn a_reduce_request_reads_back_exactly(
        base in hostile_string(40),
        ops in prop::collection::vec((any::<bool>(), hostile_string(20)), 0..6),
    ) {
        let json = serde_json::json!({
            "base": base,
            "ops": ops.iter().map(|(d, c)| serde_json::json!({
                "op": if *d { "drop" } else { "disable" },
                "class": c,
            })).collect::<Vec<_>>(),
        });
        let got = parse_reduce(json.to_string().as_bytes()).unwrap();
        prop_assert_eq!(got.base, base);
        prop_assert_eq!(got.ops.len(), ops.len());
        for (g, (d, c)) in got.ops.iter().zip(&ops) {
            prop_assert_eq!(g.op, if *d { ReduceKind::Drop } else { ReduceKind::Disable });
            prop_assert_eq!(&g.class, c);
        }
    }

    #[test]
    fn an_event_is_always_one_json_line(
        a in hostile_string(60),
        b in hostile_string(60),
        which in 0u8..6,
    ) {
        let ev = match which {
            0 => Event::Prepared { summary: a, diff: b },
            1 => Event::Committed { config: a },
            2 => Event::Pending { pending: a.len() % 2 == 0 },
            3 => Event::Nothing,
            4 => Event::Denied { message: a },
            _ => Event::Error { message: a },
        };
        let line = ev.to_line();
        prop_assert!(!line.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        prop_assert!(v.get("event").is_some_and(serde_json::Value::is_string));
    }

    #[test]
    fn frames_are_the_lines_until_one_is_too_long(
        lines in prop::collection::vec(
            prop::collection::vec(any::<u8>().prop_filter("no newline", |b| *b != b'\n'), 0..40),
            0..6,
        ),
        max in 0usize..32,
        cap in 1usize..16,
        trailing in any::<bool>(),
    ) {
        let mut input = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            input.extend_from_slice(l);
            if i + 1 < lines.len() || trailing {
                input.push(b'\n');
            }
        }
        let got = runtime().block_on(async {
            let mut r = tokio::io::BufReader::with_capacity(cap, input.as_slice());
            let mut out = Vec::new();
            loop {
                let f = read_frame(&mut r, max).await.unwrap();
                let end = matches!(f, Frame::Eof | Frame::TooLong);
                out.push(f);
                if end {
                    return out;
                }
            }
        });
        let mut want = Vec::new();
        for (i, l) in lines.iter().enumerate() {
            let terminated = i + 1 < lines.len() || trailing;
            if l.len() > max {
                want.push(Frame::TooLong);
                break;
            }
            if !terminated {
                // An unterminated last line is not a request.
                want.push(Frame::Eof);
                break;
            }
            want.push(Frame::Line(l.clone()));
        }
        if !matches!(want.last(), Some(Frame::TooLong | Frame::Eof)) {
            want.push(Frame::Eof);
        }
        prop_assert_eq!(got, want);
    }

    #[test]
    fn a_public_error_is_a_bounded_prefix(
        s in prop_oneof![
            hostile_string(400),
            // Around the limit, where a cut lands mid-character.
            (250usize..262, hostile_string(4))
                .prop_map(|(n, tail)| format!("{}{tail}", "a".repeat(n))),
        ]
    ) {
        let b = bounded_message(&s);
        prop_assert!(b.len() <= MAX_PUBLIC_ERROR);
        prop_assert!(s.starts_with(&b));
        // Cut no shorter than the last whole character that fits.
        prop_assert!(s.len() <= MAX_PUBLIC_ERROR || b.len() + 4 > MAX_PUBLIC_ERROR);
    }

    #[test]
    fn the_review_escape_is_printable_ascii_and_injective(
        a in hostile_string(40),
        b in hostile_string(40),
    ) {
        let ea = relaunchd::diff::escape(&a);
        prop_assert!(ea.chars().all(|c| matches!(c, ' '..='~')), "{:?}", ea);
        prop_assert!(!ea.contains('"'));
        if a != b {
            prop_assert_ne!(ea, relaunchd::diff::escape(&b));
        }
    }
}

proptest! {
    #![proptest_config(cases(96))]

    #[test]
    fn a_private_artifact_never_lands_outside_its_directory(
        name in prop_oneof![
            3 => hostile_string(16).prop_map(|s| s.replace('\0', "")),
            1 => relative_path(),
            1 => Just("x".repeat(300)),
        ],
        bytes in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let root = TmpDir::new("artifact");
        let private = root.0.join("private");
        let got = relaunch_sys::fs::write_private_artifact(&private, &name, &bytes);
        for p in tree(&root.0) {
            prop_assert!(p.starts_with(&private), "{} escaped to {}", name, p.display());
        }
        if got.is_ok() {
            prop_assert_eq!(std::fs::read(private.join(&name)).unwrap(), bytes);
        }
    }

    #[test]
    fn hostile_paths_are_resolved_or_refused_without_panicking(rel in relative_path()) {
        let root = TmpDir::new("paths");
        std::fs::create_dir_all(root.0.join("a/b")).unwrap();
        let path = root.0.join(&rel);
        let _ = relaunch_sys::fs::read_regular_capped(&path, 64);
        let _ = relaunch_sys::fs::is_executable_file(&path);
        let _ = relaunch_sys::fs::resolve_write_target(&path);
        let _ = relaunch_sys::fs::trusted_chain(&path, |_| true, &root.0);
        let _ = relaunch_sys::fs::trusted_chain(&path, |_| true, Path::new("/nonexistent-relaunch-proptest"));
        if let Ok(dir) = relaunch_sys::fs::resolve_dir(&path) {
            // A resolved directory is absolute and simplified.
            prop_assert!(dir.is_absolute());
            prop_assert!(dir
                .components()
                .all(|c| !matches!(c, Component::CurDir | Component::ParentDir)));
        }
    }

    #[test]
    fn a_private_write_stays_in_the_sandbox(rel in relative_path(), bytes in prop::collection::vec(any::<u8>(), 0..32)) {
        let root = TmpDir::new("write");
        let sandbox = root.0.join("s");
        std::fs::create_dir_all(sandbox.join("a")).unwrap();
        // `..` may climb out of the sandbox, but never out of the root.
        prop_assume!(!rel.split('/').any(|s| s == ".."));
        let _ = relaunch_sys::fs::write_private(&sandbox.join(&rel), &bytes, &sandbox);
        let _ = relaunch_sys::fs::create_private_if_absent(&sandbox.join(&rel), &bytes, &sandbox);
        for p in tree(&root.0) {
            prop_assert!(p.starts_with(&sandbox), "{} escaped to {}", rel, p.display());
        }
    }
}

/// Engine commands that start no process and touch nothing outside the
/// sandbox below. `boot`, `reload`, `uninstall`, `ensure-hooks`,
/// `last-boot` and the `__` probes are left out: they exec or spawn.
const SAFE_COMMANDS: &[&str] = &[
    "import",
    "set-exec",
    "drop",
    "set-delays",
    "list",
    "propose",
    "snapshot",
    "last-session",
    "install-signed",
    "boot-skip",
    "boot-disable",
    "boot-enable",
    "save",
    "generate",
];

fn engine_arg() -> impl Strategy<Value = OsString> {
    prop_oneof![
        3 => hostile_string(16).prop_map(OsString::from),
        2 => prop::sample::select(vec![
            "--json", "--class", "--workspace", "--address", "--pre", "--post", "--exec",
            "--merge", "--restore", "--open", "--yes", "--", "-", "-x", "--class=",
            "--pre=99999999999", "--exec=",
        ])
        .prop_map(OsString::from),
        1 => prop::collection::vec(any::<u8>().prop_filter("no NUL", |b| *b != 0), 0..8)
            .prop_map(OsString::from_vec),
    ]
}

fn engine_command() -> impl Strategy<Value = OsString> {
    prop_oneof![
        4 => prop::sample::select(SAFE_COMMANDS).prop_map(OsString::from),
        1 => hostile_string(12)
            .prop_filter("not a command that spawns", |c| {
                !c.starts_with("__")
                    && !["boot", "reload", "uninstall", "ensure-hooks", "last-boot"].contains(&c.as_str())
            })
            .prop_map(OsString::from),
    ]
}

/// An engine environment where every path is inside `root` and every program
/// it might run does not exist.
fn sandbox_env(root: &Path) -> relaunch_engine::env::Env {
    let missing = root.join("missing");
    relaunch_engine::env::Env {
        config_dir: root.join("config"),
        config_dir_named: true,
        proc: relaunch_engine::host::Proc::live(),
        app_dirs: vec![root.join("applications").display().to_string()],
        path: missing.display().to_string(),
        hyprctl: missing.join("hyprctl").into_os_string(),
        autostart: Some(root.join("autostart.lua")),
        hyprland_lua: Some(root.join("hyprland.lua")),
        hypr_conf: Some(root.join("hyprland.conf")),
        plugin_dir: Some(root.join("plugin")),
        engine_bin: Some(root.join("bin/relaunch")),
        anchor_bin: missing.join("relaunch-anchor"),
        anchor_lua: missing.join("anchor.lua"),
        relaunchctl: missing.join("relaunchctl"),
        state_root: None,
    }
}

proptest! {
    #![proptest_config(cases(128))]

    #[test]
    fn any_engine_argv_is_handled_without_panicking(
        cmd in engine_command(),
        args in prop::collection::vec(engine_arg(), 0..6),
        stdin in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        let root = TmpDir::new("cli");
        let env = sandbox_env(&root.0);
        let mut argv = vec![cmd];
        argv.extend(args);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut input = stdin.as_slice();
        let mut io = relaunch_engine::cli::Io {
            stdin: &mut input,
            stdout: &mut out,
            stderr: &mut err,
        };
        let code = relaunch_engine::cli::run(argv, &env, &mut io);
        prop_assert!((0..=2).contains(&code), "exit {}", code);
        for p in tree(&root.0) {
            prop_assert!(!p.starts_with(root.0.join("missing")));
        }
    }
}
