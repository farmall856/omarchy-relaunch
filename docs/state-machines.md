# State machines

Every piece of Relaunch that moves through more than one step, with its states,
where it lives, how it is made atomic, how it is verified, and what is still
open. Suspicions that were reproduced are in `docs/bug-inventory.md` (B-numbers);
the TLA+ specs and their expected verdicts are in `docs/tla/`.

Risk: **high** = can sign, delete or launch the wrong thing; **medium** = can
leave the user's desktop or files in a wrong state they would notice;
**low** = a wrong or confusing message, or a retry.

| # | Machine | Code | Risk | Verified by |
|---|---|---|---|---|
| 1 | relaunchd per-uid authority (prepare, authorize, reduce, purge, leases) | `core/crates/relaunchd/src/engine.rs`, `txn.rs`, `store.rs` | high | `RelaunchAuthority.tla` (TLC); `proptests/tests/txn.rs` (model-based); `relaunchd/tests/engine.rs`, `repro_txn_races.rs` |
| 2 | relaunchd process lifetime (activation, in-flight guard, idle exit) | `relaunchd/src/main.rs` | low | review only (B7) |
| 3 | relaunchctl driver (one change, end to end) | `relaunchctl/src/driver.rs`, `bus.rs` | medium | `driver.rs` unit tests; Model 1 |
| 4 | Panel change lifecycle (TxnLifecycle) and action queue | `TxnLifecycle.js`, `Panel.qml` | high | `RelaunchTxnFixed.tla` (archive, Model 1); `tests/txn-lifecycle.test.js`, `txn-races.test.js` |
| 5 | Enrollment and keys | `relaunchd/src/store.rs`, `engine.rs` (enroll on first commit, purge) | high | `RelaunchAuthority.tla` (EnrollFresh, Reachable_Reenrolled); `store_umask.rs` |
| 6 | Boot: verify, flags, launch, placement | `relaunch-anchor/src/boot.rs`, `verify.rs`, `main.rs` | medium | `BootCorrelate.tla` (TLC, window matching); `boot.rs` unit tests with `Fake` host; `tests/anchor.rs`; real reboots (`docs/laptop-test-plan.md`) |
| 7 | Last-boot record | `relaunch-anchor/src/report.rs`, `LastBoot.js` | low | `report.rs` tests; `tests/last-boot.test.js` |
| 8 | Capture (windows -> proposal) | `relaunch-engine/src/propose.rs`, `capture` | medium | `tests/capture-test.sh`, differential, `restore-parity.sh --live` |
| 9 | Boot-tools install, update, wiring (CoreInstall) | `CoreInstall.js`, `Panel.qml`, `hooks.rs` | medium | `tests/install-test.sh`, `hooks-test.sh` |
| 10 | Removal (panel, engine `uninstall`, shim teardown, package `post_remove`) | `hooks.rs`, `relaunch` (shim), `packaging/arch/omarchy-relaunch.install` | high | `hooks-test.sh`, `install-test.sh`, `pkgbuild-test.sh`; B1, B2 |
| 11 | Root's review of a change (wait, fetch, show, decide, deadline) | `relaunchd/src/confirm.rs`; `relaunchctl/src/confirm.rs`, `screen.rs`, `root_desk.rs` | high | `RootConfirm.tla` (TLC, `SignsWhatWasShown`, two mutants); `confirm.rs` and `screen.rs` unit tests; `relaunchd/tests/root_confirm.rs`; `proptests/tests/display.rs` |

## 1. relaunchd per-uid authority

**States per uid:** no store; enrolled store at generation g; one pending
transaction (`Prepared`, `Authorizing`) owned by one D-Bus connection; one
`PurgeCheck` record.

**Transitions:**
- `prepare`: one lock hold. Refuses a second pending change from another
  connection while one is live; replaces this connection's own.
- `authorize`: phase 1 under the lock (expiry, sender, generation and
  enrollment check, then `Authorizing`); phase 2 root's review without the
  lock (section 11); phase 3 under the lock (re-check, then commit through
  `store.publish_gen`, which refuses a generation regression).
- `reduce`: one lock hold, no prompt. A removal from the current list always
  goes through; another connection's pending change becomes stale
  (decision 4).
- `purge`: two lock holds around the polkit check, linked by a `PurgeCheck`
  record with a 120 s deadline.
- Lease end: TTL 180 s (`expired_at`: `now - created >= ttl`); a disconnect
  reaches `invalidate_sender` through NameOwnerChanged.

**Atomicity, as modelled:** each lock hold is one TLA+ action; the
challenge (root's review for Authorize, polkit for Purge) is split into ask
and answer; the disconnect is two steps (the
connection leaves, then the watcher runs), which is what makes
`Reachable_CommitForGone` reachable: a check that has already answered can
still commit for a connection that has left but has not yet been seen to
leave (the documented T1 window).

**Invariants checked (TLC, `Conns={c1,c2}`, `Apps={a1,a2}`, `MaxGen=3`,
`MaxEnroll=2`, one crash; 13,288,076 distinct states):** NoLostUpdate,
NoPromptForStale, NoCommitAfterWatch, NoPurgeAfterWatch, OneSlot,
PendingIsLive, EnrollFresh, GenMonotone. Ten `Reachable_*` sanity properties
are each violated, and five seeded bugs are each caught by the invariant
meant to catch them.

**Model-based test:** `core/proptests/tests/txn.rs` drives the real `Engine`
with random Prepare/Authorize/Reduce/Purge/Disconnect/Tick sequences across
three senders, including a Reduce during a running check, and checks
pending state, generation and signature after every step. Its checks map
to the model's invariants:

| Model invariant | Check in `txn.rs` |
|---|---|
| NoLostUpdate | an authorize whose prepare predates a Reduce or Purge (epoch changed) returns `Stale` and signs nothing |
| NoPromptForStale | a Reduce during the polkit check makes the approved change `Stale` (`a_removal_during_a_check_makes_the_approved_change_stale`) |
| NoCommitAfterWatch, PendingIsLive | a Disconnect of the sender clears the pending change; `has_pending`/`any_pending` equal the model after every step |
| OneSlot | a second Prepare while one is pending returns `Busy` |
| GenMonotone | the stored generations stay equal, step by one, or reset to 0 by a purge (`the_lifecycle_matches_the_model`) |
| EnrollFresh, NoPurgeAfterWatch | not checked here: covered by `relaunchd/tests/engine.rs` (`purge_then_reenroll_yields_a_new_enrollment_id`, `one_purge_check_per_uid_and_a_disconnect_cancels_it`) |

Every committed list is verified against the signing key and equals the
proposal that was prepared, so what was reviewed is exactly what was signed.

**Open:** none in relaunchd. Freshness across a purge and re-enrolment (S6)
is not a bug here: a transaction freezes the enrollment id at prepare and
phases 1 and 3 check it together with the generation
(`engine.rs` `head()` comparisons), so a change prepared before a purge cannot
commit after a re-enrolment; and a `config.json` signed by the old key fails
signature verification at boot. The engine's own out-of-date hint compares
generations only, so it can call such a list current; it is a hint, not a
gate. Merge or edit after a concurrent Reduce is the decided limit
(decision 2).

## 2. relaunchd process lifetime

D-Bus activated; every method holds a `Busy` guard inside `run_blocking`;
the process exits after 30 s with no call in flight, no live lease and no
call finished in the last 30 s. A purge's polkit check runs inside
`run_blocking`, so idle exit cannot happen during it. **Open:** a call is
counted only once `caller()` has finished its own D-Bus round trips (B7).

## 3. relaunchctl driver

`commit`: Prepare, print the review, Authorize (blocks until root's review
answers, or the lease ends), print the outcome. `status`: whether relaunchd
is reachable. `authorize-changes`: root's review (section 11). `reduce`: one call. `purge`: one call. The process's exit
reaches relaunchd as a disconnect, which drops its lease. Exit status is 1
for both "failed" and "not approved" (B6).

## 4. Panel change lifecycle and action queue

`TxnLifecycle.js` is a pure state machine: `attempt`, `resolved`,
`committing`, `authorizing`, `inWindow` (Authorize sent; the answer is given
in the Relaunch window), `reduceSent`, `installing`, `confirmDrop`,
`mergedText`, `notice`, `review`, `outcome` ∈ {committed, nothing, error,
denied, cancelled}. Every
input names its attempt; `resolve()` is the single terminal transition;
`committing` is released only when the attempt is resolved, its child has
ended and a committed list is installed. After Authorize a cancel in the
panel only says to choose No in the Relaunch window. `openAuthorizeWindow`
opens that window; `authorizeFinished` reports the final outcome once (after
the install, for an applied change), and the panel reopens on it.
Panel.qml's action queue runs one engine process at a time.

Model 1 (`docs/tla/RelaunchTxnFixed.tla`, 248,800 distinct states) covers
prepare to install with crash and restore, for expanding edits; the
pre-fix model `RelaunchTxn.tla` is its mutant, and each of its three bugs is
caught. **Not modelled:** Reduce from the panel, and the `denied` outcome
as distinct from an error. `install-signed` now refuses a superseded list,
which the model still allows, so the model over-approximates the code there
and its safety results still hold for it.

## 5. Enrollment and keys

First commit for a uid with no store enrols: a new signing key and
`public.json` with a fresh enrollment id at generation 1. Purge deletes both.
EnrollFresh (TLC) checks that a re-enrolment never reuses an id. Keys are
written 0600 under a 077 umask (`store_umask.rs`).

## 6. Boot

`verify` (signature, uid, user, generation against `public.json`), then the
flags (`disabled`, then `skip-once`, which is consumed), then launch in
rounds by workspace and watch for each window, placing it. **Open:** a
`skip-once` survives a boot that failed verification (B4).

**Window matching** (`BootCorrelate.tla`): the window list is read before the
first launch, retrying a failed read for up to the correlate time; every
window it lists is never taken. If no read succeeds, a launch takes only a
window carrying the pid it spawned, and a launch left without one is
reported `unmatched`. TLC checks NoPreexistingMoved,
OneWindowOneLaunch and ByPidOwnOnly (4,113 states); five sanity properties
are reached, and the two seeded bugs (`noBaseline`, the code before the B3
fix, and `knownStale`) are caught. The model's accepted limit,
`Reachable_StrangerTaken`: with a first read, matching is by class, so
another process's window of that class mapped during boot can be taken.
The unit tests tie it to the code: `a_failed_first_read_is_retried_before_anything_launches`
(ReadFails then ReadSucceeds), `without_a_first_read_only_a_window_of_the_launched_process_is_placed`
(GiveUp, then Take by pid) and `a_window_open_before_boot_is_never_taken_when_the_first_read_fails`.

## 7. Last-boot record

Written by the anchor after every boot as `last-boot.json` and
`last-boot.log`; read by the panel (`LastBoot.js`). It is only written when
boot runs, so an `emit-lua` that refuses to run the anchor leaves the
previous record in place (S1, not reproduced).

## 8. Capture

Reads `hyprctl clients`, `/proc/<pid>/cmdline` and the `.desktop` index, and
proposes one entry per window. Pids are those of the process that owns the
window, which for apps started through `uwsm-app` is the wrapper (S10); pid
reuse between the read and the cmdline read is possible but needs a window
to close and a new process to take its pid in that moment (S11). Neither was
reproduced.

## 9. Boot-tools install, update, wiring

`CoreInstall.js`: `checking` -> `missing` | `unwired` | `ready`; `installing`
-> `wiring` -> `ready`; from `ready`, `checking-updates` ->
`update-available` -> `updating` | `reinstalling` -> wiring. Only a probe of
the installed files decides an attempt (a terminal exits 0 when aborted);
replies carry their op and stale ones are ignored.

## 10. Removal

Panel: remove the user's part (engine `uninstall --yes --json`: purge the key
through relaunchctl, then the login line, config dir and plugin dir), then
offer the package. Package `post_remove` deletes `/var/lib/omarchy-relaunch`.
The plugin's `relaunch` shim runs the engine when it is installed, and on its
own performs a teardown that needs no engine, for `uninstall --yes` and for
the panel's `uninstall --yes --json` (one JSON reply, then the plugin folder
two seconds later, as the engine does). It removes nothing while the key
store holds this user's key. Tested end to end in `tests/install-test.sh`; it
is one process running a fixed sequence, with nothing to interleave, so it
has no TLA+ model. **Open:** B6.

## 11. Root's review of a change

**States per uid in relaunchd (`RootConfirm`):** no slot; a slot holding the
waiting document, its digest and its deadline (the lease's remaining time,
rounded down); an answer. Early cancels are kept, oldest evicted first.

**Transitions:** Authorize's phase 2 inserts the slot and waits; root's
program fetches it once (`PendingReview`, root only), draws both views from
that one document, and answers with `Decide(uid, digest, yes)` (root only).
A Yes is taken only for the waiting document's digest and only before the
deadline; a No needs no digest. The wait ends on an answer, the deadline, or
a cancel (disconnect, invalidation, a prepare that drops the expired change).
The screen's countdown is relaunchd's time, read at every redraw.

**Verified:** `RootConfirm.tla` (`SignsWhatWasShown`, with `refetch` and
`noDigestCheck` mutants caught). **Assumed, not modelled:** what is drawn
reaches the person and the Yes is theirs (see `docs/design/signing.md`, "Root
review of a change").
