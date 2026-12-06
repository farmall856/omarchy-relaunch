# Signing

## Known limit: a change can be lost between signing and saving

**Decided by the user; do not reopen it in a review.** `relaunchd` does not
keep the signed list. It returns the list once, and only `install-signed`
saves it. If the panel, its helper or the session dies in between, that change
is gone and `config.json` is one generation behind, so nothing launches at
login. `list` reports `outOfDate`, the panel says the change was lost, and
**Restore last saved list** (`propose --restore`) signs the list on disk again
as a new generation. Its review shows every app as added, because `relaunchd`
treats a base older than its current generation as empty.

Until it is restored, the engine refuses edits built on the old list; Capture
is allowed, because it replaces the list. One narrow race remains: a crash, then
a new edit that passes that check, then the approval of the interrupted change
arriving. The edit then signs over that change with no alert. It needs
`relaunchd` to notice the dead helper only after the shell has restarted.

Storing the list as root, and having `relaunchd` refuse an old base, were both
put to the user, who set them aside.

**A removal always goes through. Also decided by the user** (2026-11-29).
Reduce does not evict another connection's pending change or cancel its
review. It advances the generation, so `Authorize` refuses that change as
stale, before the prompt if it can. A program running as the user can
therefore make a pending approval go stale by removing or disabling a pin, and
the user has to try again. It cannot get anything added to the list that way.
The alternative, refusing a removal while a change is pending, let such a
program block removals for as long as it liked.

## Root review of a change: what it relies on

A change is signed only after root's `relaunch authorize-changes`, started
through `sudo` in a terminal, has shown it and the person has answered Yes.
relaunchd signs only the document whose digest root's program displayed
(`docs/tla/RootConfirm.tla`, `SignsWhatWasShown`). That proof assumes two
things the code cannot prove: what is drawn reaches the person's eyes, and
the Yes comes from that person. The program does what it can for both. It
draws and reads only on the controlling terminal (`/dev/tty`), never on
standard output. It turns off line wrap and places every row itself,
measuring every non-ASCII character as two cells, so no row can push another
off the screen. Nothing typed counts until a second has passed with nothing
typed after the list appeared, so typing under way when it opened (the rest
of a password once a fingerprint was accepted, say) is dropped. No single key
answers Yes: `y` only selects it, and Enter submits the selection. Each escape
sequence is read to its end, even across two reads, so no byte of one is a
key.

**Outside the boundary: a process running as the user that owns the
terminal.** Such a process can read the sudo password as it is typed, and
with it can become root and sign anything. It can also draw a different list
over root's, or type the Yes itself. Root's review cannot defend against it,
and polkit's would not either: the polkit agent that asks for the password
runs in the user's own session too. The review protects against a change
that is not what it looks like, not against a user account that is already
taken over. This is an accepted limit (decided 2026-12-06): a program that
can do this can also change the Hyprland configuration directly, or start
anything at login by other means than Relaunch, so redesigning the review
around it would protect nothing.

## Rules

- **Root's review shows relaunchd's own document.** `relaunch
  authorize-changes` fetches the waiting document once, draws both its views
  from it, and answers with that document's digest; relaunchd signs nothing
  else. The check code comes first, and the panel's card shows the same code.
  Commands and folders are written by the one formatter
  (`relaunch_shell::display`), so they read exactly as in the panel's edit
  field; every other text field has its hidden characters escaped (the same
  `is_hidden` test). A field counts as changed when its signed value changed,
  even when two commands read alike, and the full view (`d`) shows each signed
  command in the printable-ASCII form the panel's **Details** use
  (`relaunch_core::ascii_escape`).
- **Root's review signs nothing on its own clock.** Its countdown is
  relaunchd's deadline, read at every redraw; relaunchd takes no answer after
  it, and gives the review no more time than the change's lease has left.
- **Once a change is sent for signing, its result is always handled.** After
  Authorize, or once a reduce is sent, Cancel does not kill the helper. The
  panel starts no other change until `install-signed` has finished, and shows
  its failure as an error.
- **`install-signed` installs only the committed generation** and holds a lock
  on the config directory throughout. If there is a store and it cannot read
  the generation, it refuses; a sandboxed config directory has none. It compares
  with `public.json`, not with `config.json`: generations restart after a purge.
- **`propose` and `list` write nothing.** Only `install-signed` creates
  launchers or deletes ones no pin names.
