# Bug inventory

Found on 2026-12-03 by the property tests (`core/proptests`), the
state-machine inventory (`docs/state-machines.md`) and the TLA+ models
(`docs/tla/`). Each reproduction asserts the correct behaviour. While a
finding is open it is kept out of the gate (Rust `#[ignore]`); its fix moves
it into the normal suite. Fixed: B1, B2, B3.

Severity: **high** = signs, deletes or launches the wrong thing; **medium** =
leaves the desktop or the user's files wrong in a way they would notice;
**low** = a wrong message or a needed retry. Nothing here is high: the TLA+
models of the signing authority and the panel pipeline found no violation in
the current code.

| # | Severity | Finding | Reproduction |
|---|---|---|---|
| B1 | medium | **Fixed.** Removal after the package is gone fails for a marketplace install | `tests/install-test.sh` (the shim section) |
| B2 | medium | **Fixed.** A first word shaped like `NAME=/path` makes bash run the second word | `core/proptests/tests/shell.rs` `exec_from_argv_runs_a_program_named_like_an_assignment`, `bash_runs_the_first_word_even_when_it_looks_like_an_assignment` |
| B3 | medium | **Fixed.** An unreadable first window list at boot lets a window open before boot be moved | `relaunch-anchor` `boot::tests::a_window_open_before_boot_is_never_taken_when_the_first_read_fails` |
| B4 | low | `skip-once` outlives a boot that did not run, and a failed removal of it is ignored | `boot::tests::skip_once_is_spent_by_the_next_boot_even_one_that_launches_nothing` |
| B5 | low | A launcher's canonical `Exec` can carry a control character | `core/proptests/tests/desktop.rs` `a_launcher_canonical_exec_has_no_control_characters` |
| B6 | low | A purge the user declined is reported as a failure, with advice to retry | observed on this laptop on 2026-12-03 |
| B7 | low | relaunchd can idle-exit while a call is still resolving its caller | code reading only |
| B8 | low | A window Hyprland reports with `pid: -1` is refused as untrusted, not as having no process | `relaunch-engine/tests/edit_contract.rs` `import_of_a_window_reported_with_pid_minus_1_says_it_has_no_process` |

## B1: removal after the package is gone (medium)

README ("If the package was removed first, the same command still removes
your files") and the package's `post_remove` text both say
`relaunch uninstall --yes`. For a marketplace install, nothing puts
`relaunch` on PATH (only `install.sh` does), and `/usr/bin/relaunch` left
with the package, so the command is not found (B1b, exit 127). The panel's
own removal calls the plugin's shim with `uninstall --yes --json`; the shim,
without the engine, tears down only on the exact arguments
`uninstall --yes`, so it exits 127 and leaves everything (B1a). What stays:
`~/.config/omarchy-relaunch`, the plugin folder and the login line (which
does nothing without the package). No key or system file is affected.

**Fix:** the shim, without the engine, also answers the panel's
`uninstall --yes --json`: the same teardown, one JSON reply as the engine
gives, and the plugin folder removed two seconds later so the panel can read
the reply. The package's removal message and the README now give the
plugin's own copy, `~/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch uninstall --yes`,
which is there for every install; the test runs that line as printed, on a
PATH without `relaunch`.

## B2: an assignment-shaped program word (medium)

`Exec::from_argv(["a=/x", "printf", "%s", "ran-the-second-word"])` stores
`a=/x printf %s ran-the-second-word`; run through `bash -c` (the `__resolve`
probe, a guessed command, a typed command), bash reads `a=/x` as an
assignment and runs `printf`. `a+=x` does the same. `names_shell_syntax`
(`relaunch-shell/src/shell.rs`) treats any word containing `/` as a path, but
bash takes `NAME=value` as an assignment whatever the value holds.
Reaching it needs a process whose `argv[0]` is shaped like that; the review
shows the stored command before it is signed.

**Fix:** an assignment (`NAME=` or `NAME+=`) is shell syntax whatever its
value holds, so such a program word is stored as `exec -- …`, which bash only
ever runs as a program. A typed command is read as bash reads it: one that
starts with an unquoted `NAME=` (such as `PATH=/opt/x/bin tool`) goes through
bash, as written, instead of running `PATH=/opt/x/bin` as a program. The pin
editor shows such a program word with its `=` escaped (`a\=/x printf`), so
saving it unedited keeps the same argv.

## B3: boot moves a window that was already open (medium)

`boot::run` collects the windows present before launching with
`host.windows().unwrap_or_default()`. If that first `hyprctl clients` read
fails, the set is empty, and a window of the same class that was open before
boot is taken as the launched one and moved: the reproduction moves `0x100`
from workspace 9 to 2.

**Fix:** boot retries the read for up to the correlate time (5 s) before the
first launch. If no read succeeds, it still launches, but a launch takes
only a window whose pid is the one it spawned, which no window open before
boot can carry; the boot record says so. An app that maps its window from a
different process (a terminal server, a single-instance hand-off) is then
left where it opened, and that launch is reported `unmatched`, with the
reason, in the panel and the boot log. A boot with nothing to launch does
not wait for the list. Model:
`docs/tla/BootCorrelate.tla`.

## B4: skip-once outlives a boot that did not run (low)

The flag is checked after verification and after the `disabled` flag, so a
boot that is unverified or disabled keeps it, and the next good boot is
skipped. Its removal error is ignored, so a flag that cannot be removed
skips every boot while the record says "consumed". Whether an unverified
boot should spend the flag is a design question; the ignored error is not.

## B5: a control character in a canonical Exec (low)

`argv=["\u{7f}"]` yields a canonical `Exec` containing a raw DEL. Signed
fields must be printable, so such a launcher is refused later rather than
signed; the finding is that the refusal comes late and unexplained.

## B6: a declined purge is called a failure (low)

When the user declines the purge prompt, relaunchctl prints "It was not
approved, so nothing was changed." and exits 1, the same status as a real
failure; `uninstall` then reports "relaunchctl purge failed; nothing was
removed (retry; keep the boot tools installed until this succeeds)".

## B7: idle exit can drop a starting call (low)

The in-flight guard (`Busy`) is taken in `run_blocking`, after `caller()` has
made its own D-Bus calls. A call that arrives at the 30 s idle tick, after 30 s
with nothing finished, can be dropped when the process exits; D-Bus activation
starts a new relaunchd for the next call, so the client sees one error.

## B8: `pid: -1` is read as a process (low)

Hyprland reports `-1` for a window with no process. `Window::pid` keeps it as
`Some(-1)`, so the window counts as resolvable, its capture finds no command,
and `import` refuses it with the XWayland-trust message instead of "the
compositor reports no process". Found while writing the mutation tests; no
window on this laptop has that pid now.

## B9: a second launch of a session-restoring browser opens a stray window (medium)

Found on a real reboot (2026-12-06): Brave pinned on workspaces 2 and 9,
both `brave`. The first launch's process restored both saved windows; the
second `brave` handed off to it and opened a third, "New Tab", which no
launch took, so it stayed on the focused workspace. The class matcher had
given the second pin a restored window instead.

**Fix:** before launching a pin, boot gives it an unclaimed window of its
class owned by the process of an earlier launch in this boot with the
identical signed command that already has its own window, and launches
nothing (`reused`). Which restored window goes to which pin follows the
order they appear. Reproduction:
`a_browser_that_restores_its_session_is_launched_once_for_both_windows`.

## Not bugs

- **S5** Merge or edit after a concurrent Reduce: the decided limit
  (decision 2).
- **S6** Freshness across a purge and re-enrolment: relaunchd checks the
  enrollment id with the generation (`docs/state-machines.md` §1).
- **P2** A change authorized after a purge enrols a new key: that is how a
  first enrolment works; the purge itself makes any pending change stale
  (`NoPurgeAfterWatch`, `PendingIsLive`).
- **S1, S10, S11, P3, P5–P10**: not reproduced; listed with
  their machines in `docs/state-machines.md`.
