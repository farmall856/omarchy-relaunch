# Relaunch

Omarchy Quattro bar widget that captures the current app→workspace layout and
brings those apps back on the same workspaces after a reboot or crash. The
user reviews and approves the list, and only a signed list ever launches.

This folder is the source tree. The public repo is
`github.com/farmall856/omarchy-relaunch`; plugin id is
`io.github.laytonf.relaunch`. Do not rename the id without updating
`manifest.json`, QML `moduleName`, `install.sh`, and `git-init.sh`.


## Architecture

There is no background recorder. `relaunchd` starts on demand over D-Bus and
exits when idle; it watches nothing.

| Piece | Runs as | Role |
|---|---|---|
| `BarWidget.qml`, `Panel.qml`, `Overlay.qml` | user | Bar button, popup, last-boot log. They run the programs below and never call `hyprctl`. |
| `TxnLifecycle.js`, `CoreInstall.js`, `LastBoot.js` | user | Panel logic without QML, so `node --test` runs it: one change to the list, the boot tools' install and setup, the boot notice. |
| `relaunch` (repo root) | user | Shim: runs `/usr/lib/omarchy-relaunch/relaunch`. Without that engine it can only do `uninstall --yes`. |
| `core/crates/relaunch-engine` | user | The `relaunch` engine: list, capture, edits, installing a signed list, boot flags, hooks, uninstall. It signs nothing. |
| `core/crates/relaunchctl` | user | One change per process, between the panel (stdin/stdout) and `relaunchd`. |
| `core/crates/relaunchd` | **root** | The signing service. Parses, validates, diffs and signs a user's list. It opens no path a caller names, writes in no home directory and launches nothing. |
| `core/crates/relaunch-anchor` | user (root-owned file) | At login: verifies `config.json`, then launches and places each entry. |
| `relaunch-core`, `-desktop`, `-shell`, `-sys` | — | Shared: signed format, `.desktop` parsing, quoting, bounded file I/O. |
| `tests/oracle/relaunch` | — | The retired bash engine. Only the differential tests use it. |

A change that can start something new:

1. `relaunch propose` (or `import`, `set-exec`, `set-delays`) prints a proposal
   built on the installed `config.json`. It writes nothing.
2. The panel gives it to `relaunchctl commit`, which calls `Prepare`.
   `relaunchd` returns its own summary and diff, and the panel shows them.
3. On **Authorize**, polkit asks for the user's password or fingerprint
   (`auth_self`, never cached). The dialog's one line is `relaunchd`'s: the
   check code the review also shows, then a short form of the change.
4. `relaunchd` signs, advances the generation, and returns the document.
   `relaunch install-signed` writes the launchers, then `config.json`.

A change that can only start less (`relaunchctl reduce`) needs no prompt. It
is refused if it changes nothing. Otherwise it always goes through, and a
change another connection has pending goes stale.

At login `hyprland.lua` runs the root-owned `anchor.lua`, which accepts one
thing from `relaunch-anchor emit-lua`: the registration of
`relaunch-anchor boot`. Boot verifies the list again (signature, uid, user and
**exact** generation), checks each launcher file's SHA-256, starts each as argv
through `uwsm-app` with no shell of its own, and moves each new window to its
workspace. A list that does not verify launches nothing.

Root-owned state, never in the repo: `/var/lib/omarchy-relaunch/<uid>/` holds
the user's private signing key (readable only by root) and `public.json` (world
readable: public key, generation). **It does not hold the list.** Removing the
package deletes all of `/var/lib/omarchy-relaunch`; an upgrade does not.

Per-user files, never committed, in `~/.config/omarchy-relaunch/`:

- `config.json` — the signed list; `launchers/` — each pin's `.desktop` file
- `overrides.json` — user `class → exec` exceptions (starts empty)
- `disabled`, `skip-once` — boot flags
- `last-boot.json`, `last-boot.log` — the last login's report
- `last-session.json` — written only by `relaunch snapshot`, run by hand
- `rules.lua` — an inspection copy; nothing loads it

Outside it: the plugin in `~/.config/omarchy/plugins/io.github.laytonf.relaunch/`,
the shim in `~/.local/bin/relaunch`, and one marked line in `hyprland.lua`
(`pcall(dofile, "/usr/share/omarchy-relaunch/anchor.lua")`). The panel and
`install.sh` write that line with `ensure-hooks`; `list` does not. If it is
missing, the panel shows **Finish setup**.

## Engine CLI

```
relaunch list [--json]                 # entries, rows, startup inventory, boot, outOfDate
relaunch propose [--merge | --restore] # a proposal, JSON only; signs and writes nothing
relaunch import --address ADDR         # a proposal adding one open window
relaunch import --class CLASS --workspace N
relaunch set-exec --class ID --exec-stdin
relaunch set-delays --pre MS --post MS
relaunch drop --class ID               # a reduce request
relaunch install-signed [--json]       # a signed document on stdin
relaunch boot-skip | boot-disable | boot-enable
relaunch ensure-hooks --anchor         # write or repair the hyprland.lua line
relaunch last-boot [--json] [--open]
relaunch snapshot
relaunch last-session [--json] [--diff]
relaunch reload
relaunch uninstall --yes [--json]
```

`save` and `generate` are retired and say so. `__`-prefixed probes exist only
in a build with the `fixtures` feature.

`list --json` is the widget contract; keep its fields stable. A row's `kind` is
exactly one of `relaunch`, `startup` or `running`. There is no `both`: an app
on both lists appears on both. Edits reply with `kind: "commit"` (`base`,
`proposalJson`) or `kind: "reduce"` (`reduceJson`), which the panel forwards
unparsed.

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
dialog. It advances the generation, so `Authorize` refuses that change as
stale, before the prompt if it can. A program running as the user can
therefore make a pending approval go stale by removing or disabling a pin, and
the user has to try again. It cannot get anything added to the list that way.
The alternative, refusing a removal while a change is pending, let such a
program block removals for as long as it liked.

## Invariants

- **Stored data must be visible and manageable by the user.** Everything
  Relaunch keeps on disk has to be inspectable and editable through the
  panel. Data recorded outside that surface is not acceptable no matter how
  useful it would be, and window titles are the sensitive case — they carry
  document names, URLs, email subjects and chat contacts, unlike the class
  names in the entry list. Any new persisted field owes an answer to "where
  does the user see and manage this?" before it is added. Capture must be
  something the user initiated; no background sampling, no timers, no daemon.
- **Relaunch is best-effort, not mission critical.** In the user's words: it
  "mostly restores your desired window config and if it doesn't then the
  fallback is to do what you would have done anyway. Nothing lost." So a
  feature that trades user control, privacy or predictability for more
  complete restoration loses that trade. Degrade gracefully instead of
  reaching for more data.
- **Nothing unsigned launches, and only `relaunchd` signs.** The caller's uid
  comes from D-Bus, never from an argument. An expanding change or a purge
  needs a fresh `auth_self`.
- **The approval dialog shows `relaunchd`'s words.** `diff::prompt` is one
  line of at most `MAX_PROMPT_BYTES`, because Omarchy's dialog shows one line
  and cuts the middle out of a longer one. The check code comes first; names
  are shortened, quoted and escaped, `$` included (polkit expands `$(key)`);
  commands never appear. The review's first line shows the same code. The
  panel is user-writable, so the code helps only a user who compares the two.
- **Once a change is sent for signing, its result is always handled.** After
  Authorize, or once a reduce is sent, Cancel does not kill the helper. The
  panel starts no other change until `install-signed` has finished, and shows
  its failure as an error.
- **`install-signed` installs only the committed generation**, when it can
  read it, and holds a lock on the config directory throughout. It compares
  with `public.json`, not with `config.json`: generations restart after a purge.
- **`propose` and `list` write nothing.** Only `install-signed` creates
  launchers or deletes ones no pin names.
- A pin is one command, per window class, per workspace, with a stable
  `relauncher-<id>`. Windows identical in all three are one pin. The id, never
  the label, is the key.
- Match `initialClass`, not `class`. Brave/Electron mutate class after launch.
- **Commands are argv.** Each launcher's `Exec` is parsed and run as argv.
  Quote each element; never join an argv with spaces, or `bash -c 'dua i /'`
  becomes `dua` with no arguments. A typed command that needs a shell
  (expansion, `~`, braces, globs, operators) is stored as `bash -c <text>`;
  plain words are stored as argv.
- A terminal's foreground command is captured with it. Do not special-case
  wrappers or name applications. If the terminal's children have different
  foreground groups (several windows or tabs in one process), nothing says
  which belongs to the window, so it is not looked inside.
- A command line that is not UTF-8 is never altered, and its parent's is never
  used instead. A working directory is captured only if it exists; if it has
  gone by login, the app starts without it.
- Boot never starts Relaunch itself. The test is whether the command runs
  Relaunch, not whether it mentions it, and a refused entry is in the boot log.
- **Omarchy web apps are the one sanctioned reverse `.desktop` lookup for a
  launch command.** Chromium encodes an `--app=<url>` window class as
  `brave-<host>_<path with / as _>-Default`, which no `StartupWMClass`,
  desktop-file id or `Name` can match, and `/proc` cannot help either:
  Chromium merges the request into its existing process, so a web-app window
  reports the *main browser* argv with no `--app=`. Resolution therefore
  derives the identity **forward** from `Exec=omarchy-launch-webapp <URL>`
  and compares encoded strings exactly. The class is never decoded back into
  a URL — `/` → `_` is lossy, so `/foo/bar` and `/foo_bar` collide. Query and
  fragment are excluded because Chromium discards them; an empty path and `/`
  are already identical at the source. This is a deterministic exception to
  the rule above, not a softening of it: it reconnects an exact app-mode
  identity to the exact user-maintained launcher that produced it, rather
  than inferring an executable from a cosmetic `Name`. The tier sits after
  the exact `StartupWMClass` and desktop-id matches and before `Name`.
- The web-app index applies XDG desktop-ID masking: the highest-priority file
  bearing an id claims it, **including** a `Hidden=true` or non-web-app
  override, so a user copy genuinely replaces the system entry. After
  masking, two surviving distinct ids yielding one identity mark that
  identity ambiguous and unresolvable. This masking is scoped to the web-app
  map only — the class/id/`Name` maps keep their first-wins-per-key
  behaviour, and general XDG masking is a separate change.
- Only `brave-…-Default` is supported, the form verified on hardware. Custom
  Chromium profiles and other browsers stay unresolved and keep the existing
  cmdline fallback and its `unverified` flag. Do not broaden the matcher by
  guessing at suffix formats.
- **There is no correlation between entries and startup lines.** Earlier
  versions stored `startupKeys` on each entry so `o.launch_on_start("brave")`
  could be matched to a saved `brave-browser` entry and merged into a single
  `kind: both` row. That existed only to hang the "Delete startup config"
  action off the merged state. With no such action the correlation earns
  nothing, so it is gone: entries and startup lines are listed independently,
  and an app on both lists simply appears on both. Both fields are read as
  unknown keys in an old config and dropped by the next write.
- Web-app identity follows `GURL::host()`/`GURL::path()`: userinfo and port
  excluded, dot segments removed by a literal transcription of RFC 3986
  5.2.4. A segment-stack approximation is **not** equivalent — it drops empty
  segments and the trailing slash a final `.` or `..` produces, so `/a/b/..`
  would give `/a` instead of `/a/` and `/a//b` would give `/a/b`. Those are
  different Chromium identities. A URL with no scheme is not a GURL and is
  rejected.
- Web-app masking keys on the case-sensitive XDG desktop-file id (path
  relative to `applications/`, `/` → `-`), not a lowercased basename:
  `Foo.desktop` and `foo.desktop` are distinct ids, and `foo/bar.desktop`
  claims `foo-bar`.
- Recapture never relabels an `overrides-table` entry. Its exec is the user's
  text and is protected, so a label describing the live hosted command would
  describe something it does not run.
- `list` partitions the open windows; it never filters one out. Every window
  `hyprctl clients` reports is exactly once either a stored pin's window (the
  `relaunch` row's `windows`) or a `WINDOWS NOT IN RELAUNCH` row, `addable` or
  `unsupported` with its reason. Which one is decided only by
  `propose::standings`, the matcher Save and `import` use; do not add a second
  matching rule anywhere. So `list` captures each window (`.desktop` index,
  `/proc`), but it still writes nothing. The panel's + imports by compositor
  address.
- Float/tile follows the live window, like workspace. An absent `float` means
  "unknown" and changes nothing.
- Placement is launch-and-move: boot moves only windows that were not there
  before. There are no window rules, so a window opened later is not affected.
  The waits are bounded; nothing keeps watching after boot.
- Key derivation folds **ASCII only**, whatever the locale. Anything else can
  collapse distinct `.desktop` keys.
- Skip special/negative workspaces (`Workspace.ID < 1`) and empty classes.
- Strip `\r` before anything else when parsing a `.desktop` file. Matching a
  section header first means `[Desktop Entry]\r` matches nothing and a CRLF
  file contributes no `Exec`, `Name` or `StartupWMClass`. For a web app that
  is worse than losing the file: it still claims its desktop id and registers
  no launcher, masking a valid lower-priority one.
- **Never rename onto a user-facing path without resolving symlinks first**, or
  a dotfiles-managed link is destroyed. Temp files go beside the resolved
  target. Use the writers in `relaunch-sys`. Relaunch's own report files are
  the exception: whatever is at their name is replaced, never followed.
- **File modes: preserved for the user's files, enforced for ours** (files
  0600, the config directory 0700). Ours are created private, never tightened
  afterwards; `ensure-hooks` fixes older installs.
- A `config.json` that does not parse is an error, never an empty list.
- **`relaunch boot` has no once-guard.** There is no lock, no completion
  marker, no runtime-dir validation and no `--force`; boot simply runs. The
  guard existed to survive a second registration — a hand-written
  `o.exec_on_start("relaunch boot")`, a doubled `dofile` of the loader, a
  half-finished migration — and every one of those is a hand-edited config,
  which the promises above put out of scope. It was deleted in full, along
  with its tests. Do not reintroduce it, and do not replace it with something
  smaller that does the same job.
- **The engine never classifies Lua it did not write.** There is no migration
  of anything the user or another tool put in a config file, and no attempt to
  recognise one.
- Uninstall removes our bootstrap from `hyprland.lua` by **exact match** on the
  marker and on lines Relaunch has written. `hooks.rs` names every released
  one: add to that list when the line changes. The rest of the file is kept
  byte for byte.
- **Removal order.** This user's part first: the purge (a failed purge removes
  nothing), the bootstrap, the config directory, the shim, then the plugin,
  which the panel runs from. Then the panel offers to remove the package. It
  does not offer that alone, which would leave this user's files behind. If
  the package went first, `relaunch uninstall --yes` still works through the
  shim, whose teardown must match `hooks.rs`. Up to its `exec`, the shim reads
  no environment; its teardown uses only `HOME` and `XDG_CONFIG_HOME`.
- After the package is removed, other users keep their `pcall(dofile, …)` line
  until they uninstall. It does nothing without the package.
- The package's removal hook deletes `/var/lib/omarchy-relaunch` and does
  nothing else; no other hook changes anything. Do not call `systemctl` there:
  the marketplace's security check flags it.
- Only `relaunchd` runs as root. The panel uses `sudo` only in a terminal the
  user can see, to change the package.
- **No speculative persistence.** If no defined feature consumes a field, it
  is not stored. `config.json` briefly carried a `windows` array recording
  every observed window, written on every save and read by nothing, kept only
  so a hypothetical per-window feature would find data waiting. It was
  removed. A field nobody reads still has to be normalized, carried through
  every command that rewrites the config, kept out of the pins, migrated, and
  tested — all to guarantee behaviour for a consumer that may never exist,
  and whose real requirements would probably not match the guess. Add the
  field back when the feature is scoped; the data is cheap to recapture and
  the invariants are not. This is the write-side counterpart to the rule
  above: do not store what nothing reads, and do not resolve at display time
  what should have been resolved at save time.
- **Relaunch never writes `autostart.lua`.** It is read for the startup
  inventory and written by nothing: no command, flag or confirmation edits it.
  Relaunch is not an autostart manager. Adding any write path here is a scope
  change, not a feature.
- Inventory only the user's `~/.config/hypr/autostart.lua`. Never list or
  edit packaged Omarchy autostart. Hide Relaunch's own hook from every list.

## QML conventions

Mirror `omarchy.clock` / `omarchy.weather`:

- **The panel's row metadata is paired with its rows by position.** Rows are
  not unique by `class`: a `startup` row and a `relaunch` row for the same app
  both exist by design. `decorate_items` emits one metadata entry per item,
  including items with no class, so the two arrays stay 1:1.
- **Every `Text` element sets `textFormat: Text.PlainText`. No exceptions, and
  none may rely on the default.** The default is `Text.AutoText`, which guesses
  per string with `Qt::mightBeRichText()` and renders as `StyledText` when the
  guess says markup — and `StyledText` supports `<img src=…>` and `<a href=…>`.
  Relaunch displays window classes, `.desktop` `Name=` values, launch commands
  and boot-log text, every one of them chosen by other software. A window class
  of `<img src="https://x/y.png">` would become an outbound request the moment
  the panel opened, and again on every refresh. Set it on new `Text` elements
  when you add them, not only on the ones showing window data today.
- **A string we did not author is never passed to a component whose rendering
  we do not control.** `hint` reaches the shell's `PanelToolTip`, whose
  `contentItem` is a bare `Text` with no `textFormat`, and `/usr/share/omarchy`
  is not ours to edit. The rule is *do not pass it*, not *escape it on the way
  in*: escaping is a mechanism that has to be maintained and got right at every
  call site, while a tooltip that never receives the string cannot fail. The
  Remove chip reads "Remove", not "Remove <app> from relaunch" — the row shows
  the name immediately to its left, so the interpolation bought nothing and was
  the only route by which untrusted text left our own `Text` elements.
- **The panel's `STARTUP APPS` box is read-only, and its rows have no
  actions.** That is the point, not an omission: the box exists so a user can
  recognise where an app they did not expect at login comes from, and every
  action such a row could carry would write `autostart.lua`. Do not add one —
  not a delete, not an ignore, not a confirmation dialog. Running windows are
  a separate box, `WINDOWS NOT IN RELAUNCH`, whose rows keep their **Add to
  relaunch** action because that writes Relaunch's own entry list. One box
  holding both made "I removed it from relaunch" read as "it moved to
  autostart", which is what issue #30 was about.

- Root type is `BarWidget` with `moduleName` matching `manifest.json` `id`.
- Expose `opened`, `open()`, `close()`, `toggle()`, `closeForPopoutSwitch()`,
  and `injectPanel()` so the bar can route popouts.
- Theme via `root.barForeground`, `Style.space()`,
  `Style.font.*`. No hardcoded palette. There is no `root.barBackground`:
  `Ui/Panel.qml` exposes only `barForeground`. For a background, use the
  shell idiom `root.bar ? root.bar.background : Color.background` (see
  `Ui/PanelSlider.qml`). Assigning the non-existent property fails at
  runtime, not at lint time — `qmllint` cannot resolve `qs.Ui` types, so it
  says nothing. Watch the journal after `omarchy restart shell` instead.
- Use `Quickshell.Io.Process` with an argument array. The panel runs the shim
  in its own plugin folder, not the one on `PATH`.
- Overlay is a second kind, not a replacement for the panel. Bar click still
  toggles the small panel; "View last boot log" summons the overlay via
  `omarchy-shell shell summon io.github.laytonf.relaunch`. There is no
  `Overlay {}` type — copy `omarchy.emojis` (`Item` + `opened`/`open`/`close`).
- After QML edits in a live install, `omarchy-shell shell rescanPlugins`
  (user plugin dir hot-reloads on save; this tree does not). A new `kinds`
  entry needs `omarchy restart shell`.

Do not edit `/usr/share/omarchy/`. Read it for the plugin contract.

## Build, test, install

```bash
./tests/gate.sh                      # everything below and more; must end "gate: ok"
(cd core && cargo test --workspace)
node --test tests/*.test.js
omarchy plugin validate .
./install.sh                         # the plugin and the login line; needs the package
```

The gate also checks that the live key store did not change. Never point a
test at the installed service or the live key.

`omarchy plugin add https://github.com/farmall856/omarchy-relaunch.git --enable`
is the supported install. The panel then installs the boot tools package.

**Two release channels.** QML, JS and the shim ship with the plugin. Everything
in `core/` and `packaging/arch/` ships only in a released package that
`packaging/boot-tools.pin` names. A change that needs both must be released and
pinned together, or a new panel runs an old helper.

## Repo / publish

Published at `github.com/farmall856/omarchy-relaunch` (public). Trunk is
`main`; feature work happens on a branch and lands through a pull request.

Marketplace submit:
https://github.com/HANCORE-linux/omarchy-plugin-marketplace/issues/new?template=submit-plugin.yml

That marketplace repo is someone else's — the account here has `pull` but not
`push`, so submission is fork-and-PR, never a direct push.

`.gitignore` already excludes generated `config.json` (and a leftover
`relaunch.conf` name from older installs). Keep it that way.

CI is one workflow, `.github/workflows/release.yml`. A pushed version tag builds
the package and attaches it to a **draft** release. It never replaces a
published one. No workflow runs the tests or reviews a pull request: run the
gate by hand. The `gh` token on this machine has had no `workflow` scope, so
a push that changes that file may be refused.

## Working with other agents

Several agents run side by side in herdr panes on this machine. They are not
interchangeable, and the split is deliberate:

| Agent | Kind | Role |
|---|---|---|
| Claude | `claude` | **The only agent that writes code.** Implements, commits, opens PRs. |
| Sol | `opencode` (GPT 5.4) | Review only. Reads diffs, reports findings. Never commits. |
| Grok | `grok` | Review only. Same terms as Sol. |

Grok was previously given implementation work and it was withdrawn after
mistakes in the resolver. Do not hand a non-Claude agent an implementation
task without the user saying so explicitly.

**Every agent on this machine runs as the same Unix user and shares one `gh`
token.** GitHub therefore cannot tell them apart — every issue, comment and
push is attributed to `farmall856` regardless of which agent made it. Do not
rely on GitHub identity to know who did what; say so in the text. It also
means any agent *can* push to `main` or close any issue. Do not.

### The loop

Review has to survive a context compaction, so it lives on the pull request,
not in a terminal pane.

```bash
# Claude, after the work is committed
gh pr create --base main --fill

# Sol / Grok, reviewing
gh pr diff <n>                                  # the change
gh pr view <n>                                  # intent
gh pr review <n> --comment --body "..."         # findings go HERE

# Claude, folding review back in
gh pr view <n> --comments
```

Rules:

- **Do not merge your own pull request.** The user merges. A reviewer's
  approval is advice, not a gate that anyone but the user may clear.
- Reference issues with a closing keyword in the PR body (`Closes #1`), not
  only a bare `(#1)` in a commit subject — a bare reference links but never
  closes, which is how eleven fixed issues stayed open.
- Issues are the queue: `gh issue list --state open`. Findings that are not
  being fixed in the current branch become issues, not PR comments on an
  unrelated diff.

### Worktrees

A reviewer that runs `git checkout` or `git stash` in the shared checkout
destroys whatever the implementer has not committed yet. Read-only *intent*
is not read-only *behaviour*. Give each non-implementing agent its own tree:

```bash
git worktree add --detach ~/Projects/rl-review origin/main
```

Separate index, shared object store, and it can check out anything without
touching the working tree.

## Session snapshot — removed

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
neither saw nor controlled. See "Stored data must be visible and
manageable" above. A periodic systemd timer was considered as the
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

## Known limitations

- **Placement is for what boot opened.** Windows the user opens later go
  wherever Hyprland puts them. Do not add standing window rules.
- **Workspace numbers, not screens.** Restore targets workspace numbers.
  Which monitor a workspace lives on is Hyprland's business, and Omarchy
  ships no workspace→monitor binding at all — only manual keybindings
  (`default/hypr/bindings/tiling.lua:34-37`). With a user's own
  workspace→monitor rules, restore follows them; without, placement across
  screens is whatever Hyprland decides. Only single-monitor is verified.
- **Non-default Chromium profiles.** A user running something other than
  `Default` gets a class this engine does not recognise, so their Omarchy web
  apps fall back to the generic browser cmdline and relaunch as a plain
  browser window. Known and deliberate: the suffix format for other profiles
  has not been verified, and guessing it risks launching the wrong app.

## Out of scope unless asked

- Live window tracking, or anything that keeps watching after boot
- Restoring terminal session contents (tmux/herdr's job)
- Editing Hyprland or Omarchy packaged files

---

# Working agreements (migrated from agent memory, 2026-09-11)

## Agent roles on this project


On the Omarchy Relaunch project (`~/Projects/relauncher`, published as
`github.com/farmall856/omarchy-relaunch`), the user runs several coding agents side by side in
herdr but does not treat them as interchangeable workers. The division of labour is deliberate:
**Claude is the only agent that writes code.** Other models are used for review and analysis only.

"Sol" is the user's name for **a GPT-5 series model running in the `opencode` agent kind** (the
pane banner has read both 5.4 and 5.6, so do not rely on a specific version), and the user
describes using it strictly for review, never for changes. Herdr has no `sol` agent kind — look for
`opencode` in `herdr agent list` instead. Grok was previously given implementation work and the
user ended that session because, in their words, "his code mistakes in the critical area were not
acceptable," which is the background to the reviewer-only stance for non-Claude models.

When proposing any multi-agent workflow for this project, do not hand write access, branches, or
implementation tasks to the non-Claude agents by default. Give them the reviewer role — reading
diffs and pull requests and reporting findings — and route the actual edits to Claude. Confirm
with the user before assuming any other model should start making changes.

## Relaunch only stores data the user can see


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

The same principle rules out storing data speculatively. Relaunch's `config.json` carried a
`windows[]` array that nothing read, kept only so that a hypothetical future per-window feature
would have real data to work with. The user had it removed: if no defined feature consumes a
field, it should not be persisted, and it can be added back when that feature actually exists.
Do not persist state in anticipation of work that has not been scoped.

## Maximum-fidelity restoration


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

## Invariants in this file may be agent-authored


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

## Confirm before relaying to Grok's pane


When collaborating with Grok (running in a herdr pane, e.g. `w1:p4`, on shared projects like the Omarchy relauncher), do not independently approve a design or fix and relay that approval to Grok's pane. Verifying a claim against the actual filesystem or code unprompted is fine, but the resulting verdict and any "go ahead and implement" instruction must be shown to the user first, and only sent to Grok after the user explicitly confirms — even when earlier turns in the same session established a habit of relaying findings or corrections without asking each time. The user drew this line explicitly after independent verification of a proposed fix was followed by an unprompted "go ahead and implement" message sent straight to Grok's pane: "stop telling grok what to do before I confirm it." Present the analysis and the proposed message to the user, then wait for confirmation, before using `herdr pane run` (or equivalent) to direct Grok's next step.
