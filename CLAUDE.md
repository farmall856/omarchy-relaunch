# Relaunch — working notes for Claude

Read `AGENTS.md` first. It holds the rules for every task and the build and
test commands. Its table says which file in `docs/` to read before changing an
area; each rule has one home, so do not restate them here. Where a document
and the code disagree, the code is right.

## What the code is

- `relaunch` (repo root): a shim that runs `/usr/lib/omarchy-relaunch/relaunch`.
- `core/`: the Rust workspace. `relaunch-engine` captures and edits,
  `relaunchctl` is the panel's client, and `relaunchd` is the root,
  D-Bus-activated service that signs the list: a change that can start
  something new only after root's review (`relaunch authorize-changes`, run
  through `sudo` in a terminal) shows it and the user answers Yes; changes that
  only remove or disable without asking; a purge through polkit. Its state is in
  `/var/lib/omarchy-relaunch/<uid>/`. `relaunch-anchor` runs as the user at
  login, verifies the signed `config.json` and launches each entry from argv,
  with no shell.
- `tests/oracle/relaunch`: the old bash engine, kept only as the differential
  oracle.
- Panel changes ship with the plugin; `core/` changes reach users only through
  a released package and the pin in `packaging/boot-tools.pin`.

## Where the project stands

- `main` is the released baseline. Check `git branch -vv`, `git worktree list`
  and `git status` for unmerged work; do not rely on a branch named in a doc.
- Boot changes need a real reboot, checked against
  `~/.config/omarchy-relaunch/last-boot.log` for `outcome: landed` (every
  window placed; `launched` means some were not) with no `MISPLACED` rows. **Nobody in a terminal session can do this**: it kills
  every session on the machine. Ask the user; never run `reboot` yourself.
- `docs/laptop-test-plan.md` is the real-hardware plan for *this* laptop
  (Framework 13 AMD 7040, `omarchy13`). Check its dates before relying on a
  result in it.

## How to verify work here

`./tests/gate.sh` is the full gate; it must end with `gate: ok`. It also checks
that the live key store is unchanged. Never point a test at the installed
service or the live key.

A green suite is not enough. Two bugs in the old engine got past one:
`.desktop` indexing skipped symlinks (every LibreOffice entry here is one), and
flattening a hosted command's argv made `bash -c 'dua i /'` start `dua` with no
arguments. So **run the gate, then prove it against a live window.**
`hyprctl clients -j` lists what is running, with real pids. Build the checkout's
engine, because the shim runs the installed one, with the `fixtures` feature,
which the `__` probes need. Without overrides it still reads the real `hyprctl`
and `/proc`:

```bash
(cd core && cargo build -p relaunch-engine --features fixtures)
export RELAUNCH_CONFIG_DIR="$(mktemp -d)"          # never the live config
E=core/target/debug/relaunch
"$E" __capture <class> <pid> false                 # what capture would record
"$E" __resolve <class> <pid>                       # {exec, source}
"$E" propose --json                                # a whole capture, unsigned
```

Remove the temporary directory afterwards. The third `__capture` argument is whether the window is XWayland. `propose`
signs nothing; only the panel's review and Authorize lead to a signed list.

A normal build reads only `RELAUNCH_CONFIG_DIR` and the standard environment
(`HOME`, `PATH`, XDG directories). The other overrides (`RELAUNCH_CMDLINE_DIR`
for fixture argv, `RELAUNCH_DATA_DIRS` for fixture `.desktop` dirs, `HYPRCTL`
and the rest, all in `relaunch-engine/src/env.rs`) work only in a build with
the `fixtures` feature, which the suites use.

For anything that ends up in a launch command, check the words it splits into:

```bash
"$E" __split "$saved_exec"
```

## House rules

- This laptop is the test fixture and the daily driver. Do not close, move, or
  relaunch the user's windows to test something. Read `hyprctl clients -j`,
  sandbox with the env vars above, and clean up any probe files and temporary
  harnesses you create.
- `~/.config/omarchy-relaunch/` is live user state. `install-signed`,
  `boot-*`, `snapshot`, `ensure-hooks` and `uninstall` write user files.
  If you do modify it, say so plainly rather than leaving it changed silently.
- Do not edit `/usr/share/omarchy/`. Read it — it is the source of truth for
  the plugin contract and for the window rules the engine has to coexist with.
- Prefer `./install.sh` over hand-copying files into the plugin dir.
