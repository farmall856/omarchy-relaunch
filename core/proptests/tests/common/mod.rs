//! Strategies and helpers shared by the property tests.
#![allow(dead_code, reason = "each test binary uses a different subset")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use proptest::prelude::*;
use proptest::test_runner::Config;
use relaunch_core::{Entry, ExecSource, Launcher, Provenance, SignedConfig, SIGNED_SCHEMA_VERSION};

/// `n` cases, unless `PROPTEST_CASES` asks for a deeper run.
pub fn cases(n: u32) -> Config {
    let mut c = Config::default();
    if std::env::var_os("PROPTEST_CASES").is_none() {
        c.cases = n;
    }
    c
}

/// A scratch directory under the system temp dir, removed on drop.
pub struct TmpDir(pub PathBuf);

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl TmpDir {
    pub fn new(tag: &str) -> Self {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "relaunch-proptest-{}-{tag}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&p).unwrap();
        TmpDir(p)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Characters chosen to hit the quoting and escaping rules, mixed with any
/// character at all.
pub fn hostile_char() -> impl Strategy<Value = char> {
    prop_oneof![
        3 => prop::sample::select(vec![
            ' ', '\t', '\n', '\r', '"', '\'', '\\', '`', '$', '%', '=', '~', '#', '*', '?',
            '[', ']', '{', '}', '(', ')', ';', '&', '|', '<', '>', '!', ':', '/', '.', '-',
            '\u{7f}', '\u{1}', '\u{1b}', '\u{85}', '\u{a0}', '\u{202e}', '\u{2028}', '\u{feff}',
            '\u{e9}', '\u{1f600}',
        ]),
        3 => proptest::char::range('a', 'z'),
        1 => any::<char>(),
    ]
}

/// A string built from [`hostile_char`]s.
pub fn hostile_string(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(hostile_char(), 0..=max).prop_map(|v| v.into_iter().collect())
}

/// A word with no NUL (which no argv can carry).
pub fn argv_word(max: usize) -> impl Strategy<Value = String> {
    hostile_string(max).prop_map(|s| s.replace('\0', ""))
}

/// `argv` as a `.desktop` `Exec` value: each word double-quoted with the
/// spec's in-quote escapes, `%` doubled.
pub fn desktop_exec(argv: &[String]) -> String {
    argv.iter()
        .map(|w| {
            let mut q = String::from("\"");
            for c in w.chars() {
                match c {
                    '"' | '`' | '$' | '\\' => {
                        q.push('\\');
                        q.push(c);
                    }
                    '%' => q.push_str("%%"),
                    c => q.push(c),
                }
            }
            q.push('"');
            q
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value written into a `.desktop` file with the format's string escapes.
pub fn desktop_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

/// A launcher file for `argv` (and `Path=`, when given).
pub fn launcher_text(argv: &[String], cwd: Option<&str>) -> String {
    let mut t = format!(
        "[Desktop Entry]\nType=Application\nName=App\nExec={}\n",
        desktop_value(&desktop_exec(argv))
    );
    if let Some(cwd) = cwd {
        t.push_str(&format!("Path={}\n", desktop_value(cwd)));
    }
    t
}

/// The pin id for `n`.
pub fn pin(n: u64) -> String {
    format!("relauncher-{n:016x}")
}

/// Text with no control or format character (what a signed field allows).
pub fn printable(min: usize, max: usize) -> impl Strategy<Value = String> {
    proptest::string::string_regex(&format!("[\\PC&&[^\\p{{Zl}}\\p{{Zp}}]]{{{min},{max}}}"))
        .unwrap()
}

/// One structurally valid entry for pin `id`.
pub fn entry(id: u64) -> impl Strategy<Value = Entry> {
    let sources = prop_oneof![
        Just((ExecSource::DesktopFile, Provenance::None)),
        Just((ExecSource::OverridesTable, Provenance::None)),
        Just((ExecSource::Terminal, Provenance::Host)),
        Just((ExecSource::Cmdline, Provenance::Host)),
        Just((ExecSource::Guess, Provenance::Host)),
    ];
    (
        "[A-Za-z0-9._-]{1,24}",
        1u32..12,
        proptest::option::of(any::<bool>()),
        printable(0, 24),
        printable(1, 60),
        sources,
        "[0-9a-f]{64}",
        proptest::option::of("/[A-Za-z0-9 _./-]{0,30}"),
        any::<bool>(),
    )
        .prop_map(
            move |(window_class, workspace, float, label, exec, (src, prov), sha, cwd, enabled)| {
                let class = pin(id);
                Entry {
                    launcher: Launcher {
                        path: format!("/home/u/.config/omarchy-relaunch/launchers/{class}.desktop"),
                        sha256: sha,
                    },
                    class,
                    window_class,
                    workspace,
                    float,
                    label,
                    exec,
                    exec_source: src,
                    provenance: prov,
                    cwd,
                    enabled,
                }
            },
        )
}

/// A valid signed document, entries in canonical order.
pub fn signed_config() -> impl Strategy<Value = SignedConfig> {
    let entries = prop::collection::btree_set(any::<u64>(), 0..6)
        .prop_flat_map(|ids| ids.into_iter().map(entry).collect::<Vec<_>>());
    (
        any::<u32>(),
        "[a-z_][a-z0-9_-]{0,15}",
        any::<u64>(),
        0u32..=60_000,
        0u32..=60_000,
        entries,
    )
        .prop_map(|(uid, user, gen, pre, post, entries)| {
            let mut cfg = SignedConfig {
                v: SIGNED_SCHEMA_VERSION,
                uid,
                user,
                gen,
                pre_launch_ms: pre,
                post_launch_ms: post,
                entries,
            };
            cfg.sort_entries();
            cfg
        })
}
