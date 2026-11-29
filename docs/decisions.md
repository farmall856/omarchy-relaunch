# Decisions

Why things are the way they are. Each entry says where it comes from:

- **Recorded as the user's**: the entry says the user decided it, or quotes
  them. Their quoted words are never edited.
- **Origin unknown**: nothing records who decided it.

Every agent commits under the user's name, so a commit's author is not
evidence. A rule in another file with no origin given counts as unknown. That
includes "What Relaunch promises" in `AGENTS.md`, beyond the contract recorded
as the user's below.

Recorded as the user's, and kept with their subject:

- A change lost between signing and saving is an accepted limit (2026-11-29):
  `docs/design/signing.md`.
- A removal always goes through, and a change pending elsewhere goes stale
  (2026-11-29): `docs/design/signing.md`.
- "Add windows not in Relaunch" adds only new apps, because "Capture open windows"
  already exists for updating them (2026-11-29): `docs/design/capture.md`.
- The approval dialog shows a summary and a check code (2026-11-29):
  `docs/design/signing.md`.
- Removal takes the user's part first, the shim can do it without the engine,
  and removing the package deletes the keys (2026-11-29):
  `docs/design/files-and-removal.md`.

## No speculative persistence

*Recorded as the user's: removing the `windows` array, and not storing a field
no feature reads. The rest of the reasoning: origin unknown.*

If no defined feature consumes a field, it
is not stored. `config.json` briefly carried a `windows` array recording
every observed window, written on every save and read by nothing, kept only
so a hypothetical per-window feature would find data waiting. The user had
it removed. A field nobody reads still has to be normalized, carried through
every command that rewrites the config, kept out of the pins, migrated, and
tested — all to guarantee behaviour for a consumer that may never exist,
and whose real requirements would probably not match the guess. Add the
field back when the feature is scoped; the data is cheap to recapture and
the invariants are not. In
short: do not store what nothing reads, and do not resolve at display time
what should have been resolved at save time.

## Session snapshot — removed

*Recorded as the user's: removing the hook. Rejecting the timer: see "Relaunch
only stores data the user can see". Removing the old unit's teardown: origin
unknown.*

`snapshot-hook` is gone: no systemd unit, no `--enable`/`--disable`, no
pre-shutdown trigger. It was removed on the user's decision, for two
independent reasons.

It did not work. On a real reboot the `ExecStop` fired with `hyprctl` still
answering — the ordering analysis was correct — and captured **1 of 11
windows**, because Omarchy's applications are uwsm scopes bound to the same
`graphical-session.target` with nothing ordering them after this unit. That
is a design error, not a tuning problem: ordering later moves further past
the clients, ordering earlier means the session has not begun shutting down.

More importantly, it recorded window titles to disk on a schedule the user
neither saw nor controlled. See "Relaunch only stores data the user can
see" below. A periodic systemd timer was considered as the
replacement and **rejected on the same grounds** — a timer plus a oneshot
avoids the letter of the no-daemon rule while being exactly the background
recorder the principle forbids. Do not propose it again.

`relaunch snapshot` survives as a manual command, and `last-session --diff`
still reads what it writes, because the user chose the moment of capture.

The teardown for that unit is gone too, and deliberately. It cleaned up a
service **no released version could ever have created**: the creation code was
removed in `9ebb9d2`, before the `v1.0.0` tag, so there is no installed base
carrying one. It was also the engine's only reason to invoke `systemctl`, which
is what made the marketplace security baseline flag `service-management` on the
submission. The engine now contains no reference to systemd at all, and a test
asserts that. Do not reintroduce one: a feature that needs a per-user unit needs
its own justification. (`relaunchd`'s D-Bus-activated unit is the package's.)

## Relaunch only stores data the user can see

*Recorded as the user's. From agent memory, 2026-09-11.*

In the Omarchy Relaunch project (`~/Projects/relauncher`), the user has stated a product principle
that governs what the application is allowed to keep on disk: **the data Relaunch stores should
always be visible in the UI and manageable by the user.** Anything recorded outside that surface is
not acceptable, regardless of how useful it would be.

The principle came out of rejecting a proposal to add a systemd timer that would periodically write
a window snapshot. Window titles are the sensitive part — they carry document names, URLs, email
subjects and chat contacts, unlike the window classes in the curated entry list. The user's
objection was that entries can be curated through the UI, but a background snapshot timer "is
essentially a spy in the background they can't control." What decides it is not what gets captured
but whether the user has a surface on which to see and curate it first. The user then had the
entire pre-shutdown snapshot hook feature removed rather than repaired.

The user's framing of the stakes matters for future scope arguments: Relaunch "is not some mission
critical app. It mostly restores your desired window config and if it doesn't then the fallback is
to do what you would have done anyway. Nothing lost." So when a feature trades user control or
privacy for restoration completeness, the feature loses. Degrading gracefully is cheap here in a
way that surprising the user is not.

This qualifies the maximum-fidelity restoration principle recorded separately: fidelity governs how
completely Relaunch restores state the user asked it to capture, not whether Relaunch may observe
them continuously or retain data they cannot inspect. Manual, user-initiated capture is fine
because the user chose the moment. Do not propose background capture, periodic sampling, daemons or
timers for this project, and treat any newly persisted field as owing an answer to "where does the
user see and manage this?"

The user has also drawn a scope boundary around defensive engineering. In their words, Relaunch
should guarantee "a best effort restart process not a guaranteed one," and **hand-written or
user-modified configuration files are not Relaunch's concern.** Do not build machinery whose only
purpose is to behave correctly when a user has edited config by hand, and do not propose replacing
one such mechanism with another without justifying the replacement on its own merits. When
analysis shows a safeguard defends only against situations the user has placed out of scope, say
so plainly rather than preserving it because it already exists.

The user has stated the project's contract in full, and it bounds how much engineering any
problem deserves. Relaunch makes a **best effort** to launch the user's chosen applications into
their workspaces. It cannot control how those applications behave at startup, and does not try to:
when an application does not come back correctly, the user's remedy is to stop launching that
application through Relaunch, not for Relaunch to grow machinery to compensate. Edits a user makes
outside Relaunch's own UI are not Relaunch's concern. **The only guarantee Relaunch offers is that
uninstalling it completely removes its own files and restores Hyprland to the state it was found
in.**

Use this to size solutions. When a proposal adds locking, retries, reconciliation or parsing to
cope with an application misbehaving or a config being hand-edited, it is almost certainly
over-built: say so and propose the smaller thing, or nothing. The user pushed back on exactly this
after several review rounds went into "forcing a technically complex solution to a minor problem."

## Maximum-fidelity restoration

*Recorded as the user's. From agent memory, 2026-09-11.*

Relaunch (`~/Projects/relauncher`, published as `github.com/farmall856/omarchy-relaunch`)
is an Omarchy bar-widget plugin that restores the app→workspace layout after a reboot
or crash. Its stated purpose, in the user's words, is "to restore the current state to
a restarted omarchy as closely as possible."

That principle decides scope questions. When some piece of observable per-window state
can be captured — working directory, launch arguments, floating state — the default is
to capture and restore it. Do not propose skipping a captured value on the grounds that
it looks redundant or incidental. The user made this correction after a proposal to
capture terminal working directories only where they seemed meaningful, and to skip
them for hosted TUIs whose command already encoded a path (Omarchy's Disk Usage runs as
`dua i /`). The user's reasoning: the directory is not meaningless, because the user
chose to launch the app there. Inferring intent from a command string and discarding
real observed state on that basis is the error to avoid.

The legitimate concern is robustness, not selectivity: a captured directory that no
longer exists at restore time should degrade gracefully (fall back rather than fail the
launch), which is a different question from whether to capture it at all.

A related scope decision from the same conversation: Relaunch restores one layout and
is deliberately not a project switcher. Do not add multiple named presets, even though
an adjacent third-party plugin (`monswiklund/omarchy-workspace-presets`) works that way.

## Rules in these files may be agent-authored

*Recorded as the user's. From agent memory, 2026-09-11, when every rule was in `AGENTS.md`.*

In the Omarchy relauncher project (`~/Projects/relauncher`), and in similar projects where
coding agents have written the documentation, the contents of `AGENTS.md` — including lines
phrased as firm invariants — were largely authored by the agents doing the work rather than
by the user. They record what some agent decided at the time, not a standing user requirement.

Do not cite such a line back to the user as a constraint, and do not ask permission to change
it as though changing it would override their intent. The user made this explicit after being
asked whether it was acceptable to change an AGENTS.md invariant stating that a window's
`float` value was a preserved user edit: their answer was that live state should win and
"that agent.md entry was not mine."

The user's own stated decisions are the authority; agent-authored documentation is a working
record that should be corrected whenever it conflicts with those decisions or with observed
behavior. When a project doc states something that blocks the obviously right change, treat it
as a candidate for revision rather than as a requirement, and check provenance (for example
with `git log` or `git blame`) before attributing it to the user.
