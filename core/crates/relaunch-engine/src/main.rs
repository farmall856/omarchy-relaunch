//! `relaunch`: the engine's command line. Everything is in the library.
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing,
        reason = "test code: a failed unwrap/index is a failed assertion"
    )
)]

use relaunch_engine::{cli, env::Env};

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    // Run by sudo, as root: hand over to the root-owned client at its fixed
    // path, with nothing from this environment or argv.
    if args.len() == 1 && args.first().is_some_and(|a| a == "authorize-changes") {
        use std::os::unix::process::CommandExt as _;
        let e = std::process::Command::new("/usr/lib/omarchy-relaunch/relaunchctl")
            .arg("authorize-changes")
            .env_clear()
            .env("SUDO_UID", std::env::var_os("SUDO_UID").unwrap_or_default())
            .exec();
        relaunch_sys::diag!("relaunch: cannot start relaunchctl: {e}");
        std::process::exit(1);
    }
    let env = Env::from_process();
    let (mut stdin, mut stdout, mut stderr) =
        (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = cli::Io {
        stdin: &mut stdin,
        stdout: &mut stdout,
        stderr: &mut stderr,
    };
    std::process::exit(cli::run(args, &env, &mut io));
}
