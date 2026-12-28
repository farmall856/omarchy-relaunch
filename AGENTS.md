# Relaunch

Omarchy Quattro bar widget that captures the current app→workspace layout and
brings those apps back on the same workspaces after a reboot or crash. The
user reviews and approves the list, and only a signed list ever launches.

This folder is the source tree. Development happens on the private Forgejo
repo `git.evosysllc.com/laytonf/relaunch` (remote `origin`). The public repo
`github.com/farmall856/omarchy-relaunch` (remote `github`) receives releases
only; plugin id is
`io.github.laytonf.relaunch`. Do not rename the id without updating
`manifest.json`, QML `moduleName`, `install.sh`, and `git-init.sh`.

This file holds what every task needs. The rest is in the files below: **read
the matching one before changing that area.** Each rule has one home. Add new
ones there, not here; the gate fails if this file passes 150 lines.

## Read first

| Working on | Read |
|---|---|
| components, how a change is signed, files, commands | `docs/design/architecture.md` |
| `relaunchd`, `relaunchctl`, the approval dialog, `install-signed` | `docs/design/signing.md` |
| capture, launch commands, terminals, web apps, `.desktop` files | `docs/design/capture.md` |
| login, launching, window placement | `docs/design/boot.md` |
| file writes, `hyprland.lua`, `autostart.lua`, uninstall, the package | `docs/design/files-and-removal.md` |
| QML or the panel's JS | `docs/design/panel.md`, and the `list --json` contract in `docs/design/architecture.md` |
| scope, stored data, why something is the way it is | `docs/decisions.md` |
| reviews, worktrees, other agents, publishing | `docs/contributing.md` |

## What Relaunch promises

Read this before proposing any mechanism. It decides how much engineering a problem is worth,
and several past rounds were spent building elaborate answers to problems this section says are
not ours.

**Best effort, not guaranteed.** Relaunch makes its best effort to launch the user's chosen
applications into their chosen workspaces. That is the whole ambition. A restore that misses one
window is a normal outcome, not a defect to be engineered away.

**Application startup behaviour is not ours to control.** An application that restores its own
session, opens on the wrong workspace, takes thirty seconds to map a window, or spawns a second
window of its own accord is doing something Relaunch cannot see coming and must not try to
correct. Do not add reconciliation, window-closing, retry loops or heuristics to compensate.
**When an application does not come back correctly, the user's remedy is to stop launching that
application through Relaunch.** That is an acceptable answer and should be documented as one.

**Edits made outside Relaunch's UI are not our concern.** If a user hand-edits `autostart.lua`,
`hyprland.lua` or anything in the config directory, Relaunch does not owe them correct behaviour
and must not grow machinery to detect, classify, adopt or repair what they did. Relaunch reads
its own files and the inventory it presents in the panel; that is the boundary.

**The one guarantee: clean removal.** Uninstalling Relaunch completely removes Relaunch's own
files and restores Hyprland to the state it was found in. This is the only promise the project
makes unconditionally, and it is the one place where thoroughness is warranted — every file
written must be removable, and teardown must be ordered so it still works when the pieces it
depends on are about to be deleted.

**Sizing rule.** When a proposal adds locking, retries, parsing, reconciliation or session
bookkeeping, check it against the four statements above. If it exists to cope with a misbehaving
application or a hand-edited config, it is almost certainly over-built. Propose the smaller thing,
or nothing.

## Rules for every task

- **Stored data must be visible and manageable by the user.** Everything
  Relaunch keeps on disk has to be inspectable and editable through the
  panel. Data recorded outside that surface is not acceptable no matter how
  useful it would be, and window titles are the sensitive case — they carry
  document names, URLs, email subjects and chat contacts, unlike the class
  names in the entry list. Any new persisted field owes an answer to "where
  does the user see and manage this?" before it is added. Capture must be
  something the user initiated; no background sampling, no timers, no daemon.
- *Note on the rule above, not part of its wording:* `relaunchd` starts on
  demand, exits when idle and watches nothing.
- **No speculative persistence.** Store nothing that no feature reads
  (`docs/decisions.md`).
- **User control, privacy and predictability beat a more complete restore.**
  Degrade gracefully instead of reaching for more data.
- **Nothing unsigned launches, and only `relaunchd` signs.** A caller's uid
  comes from D-Bus, never from an argument; only root's review
  (`PendingReview`, `Decide`, callable by root alone) names a uid, the one
  `sudo` ran it for. An expanding change is signed only after root's review
  has shown it and the user answered Yes, and only the document whose digest
  was shown. A purge needs a fresh polkit `auth_self`.
- **Relaunch never writes `autostart.lua`.** It is read for the startup
  inventory and written by nothing: no command, flag or confirmation edits it.
  Relaunch is not an autostart manager. Adding any write path here is a scope
  change, not a feature.
- **Clean removal is the one guarantee.** Anything new that is written must be
  removed by uninstall (`docs/design/files-and-removal.md`).
- **A change can be lost between signing and saving. That limit is decided:**
  do not reopen it in a review (`docs/design/signing.md`).
- **Every QML `Text` sets `textFormat: Text.PlainText`**
  (`docs/design/panel.md`).
- **Never edit `/usr/share/omarchy/`.** Read it for the plugin contract.
- **Only Claude writes code; other agents review.** A change reaches Forgejo's
  `main` only by a pull request that builds, has a non-author review, and that
  the user approves and merges. Nothing is pushed to GitHub by hand
  (`docs/contributing.md`).
- **The user's stated decisions are the authority.** Many rules in these files
  were written by agents. Check where one came from before calling it the
  user's (`docs/decisions.md`).

## Build, test, install

```bash
bin/build                            # compile only: the one check before a push or merge
bin/gate                             # preflight gate (preflight.toml): lint, unit, property, fixture, differential, TLC
./tests/gate.sh                      # everything below and more; must end "gate: ok"
(cd core && cargo test --workspace)
(cd core/proptests && cargo test)      # property tests; PROPTEST_CASES=N for a deep run
node --test tests/*.test.js
omarchy plugin validate .
./install.sh                         # the plugin and the login line; needs the package
```

**CI and releases.** Before a push only `bin/build` runs. Forgejo runs
`bin/gate` in the background (`.forgejo/workflows/test.yml`: pushes to `main`
and by hand on any branch) and files a Forgejo issue per failure; the
desktop-only live checks skip there and say so. A release is a `v*` tag pushed
to Forgejo: `.forgejo/workflows/release.yml` builds it, then pushes the tag to
GitHub and moves GitHub's `main` to it. GitHub's `.github/workflows/release.yml` then
makes the draft.

The gate also checks that the live key store and config dir did not change.
Never point a test at the installed service or the live key. Every harness
sources `tests/lib/isolate.sh` first: HOME, the four XDG_*_HOME and TMPDIR in a
temp root, and `isolated_rm` for every deletion. State machines and their
specs: `docs/state-machines.md`.

`omarchy plugin add https://github.com/farmall856/omarchy-relaunch.git --enable`
is the supported install. The panel then installs the boot tools package.

**Two release channels.** QML, JS and the shim ship with the plugin. Everything
in `core/` and `packaging/arch/` ships only in a released package that
`packaging/boot-tools.pin` names. A change that needs both must be released and
pinned together, or a new panel runs an old helper.

## Out of scope unless asked

- Live window tracking, or anything that keeps watching after boot
- Restoring terminal session contents (tmux/herdr's job)
- Editing Hyprland or Omarchy packaged files
