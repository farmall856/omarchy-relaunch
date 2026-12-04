//! The binary itself, for what needs no bus: an unknown mode is refused
//! before anything connects.
#![allow(clippy::unwrap_used, reason = "test code")]

#[test]
fn an_unknown_mode_is_refused_with_status_2() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_relaunchctl"))
        .arg("nonsense")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env(
            "DBUS_SYSTEM_BUS_ADDRESS",
            "unix:path=/nonexistent/relaunchctl-test",
        )
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unknown mode (8 bytes)"), "{err}");
}
