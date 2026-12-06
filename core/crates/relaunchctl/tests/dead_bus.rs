//! The gate runs every test and mutant with the system bus pointed at a socket
//! that does not exist, so no code under test, mutated or not, can reach the
//! live relaunchd or polkit. Run by the gate with `--ignored`; it connects and
//! calls nothing.

use std::time::Duration;

#[tokio::test]
#[ignore = "run by bin/gate, which sets DBUS_SYSTEM_BUS_ADDRESS"]
async fn the_system_bus_is_unreachable_under_the_gate() {
    let address = std::env::var("DBUS_SYSTEM_BUS_ADDRESS").unwrap_or_default();
    assert!(
        address.starts_with("unix:path=/nonexistent/"),
        "the gate must set a dead system bus, got {address:?}"
    );
    let attempt =
        tokio::time::timeout(Duration::from_secs(2), relaunchctl::bus::Session::connect()).await;
    assert!(
        matches!(attempt, Ok(Err(_))),
        "a dead system bus must refuse the connection at once"
    );
}
