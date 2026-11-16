# Relaunch

Omarchy Quattro bar widget that snapshots the current app→workspace layout
and writes Hyprland Lua pins so those apps come back on the same workspaces
after a reboot or crash.

This folder is the source tree. The public repo is
`github.com/farmall856/omarchy-relaunch`; plugin id is
`io.github.laytonf.relaunch`. Do not rename the id without updating
`manifest.json`, QML `moduleName`, `install.sh`, and `git-init.sh`.

## Architecture

No daemon. Save inventories windows; `relaunch boot` launches the list. The
boot hook and the workspace pins live in two files Relaunch owns outright:
`relaunch.lua` is a stable loader that registers the hook, `rules.lua` holds
the generated `o.window` pins. **Relaunch never writes the user's
`autostart.lua`.** Not automatically, not on request, not with a
confirmation. It reads it once, for the inventory, and that is all.

| Piece | Role |
|---|---|
| `BarWidget.qml` | Bar button. Follows the `omarchy.clock` popup contract. |
| `Panel.qml` | Popup UI. Shells out to `relaunch`; never calls `hyprctl` itself. |
| `Overlay.qml` | Fullscreen last-boot log. Same Item/open/close contract as `omarchy.emojis`. |
| `relaunch` | bash + jq CLI. Inventory, list edits, boot policy, rule generation. |
| `manifest.json` | Omarchy plugin schema v1, `kinds: ["bar-widget", "overlay"]`. |

Runtime files (user-owned, never commit):

- `~/.config/omarchy-relaunch/config.json` — entries and `skipOnce`
- `~/.config/omarchy-relaunch/overrides.json` — user `class → exec` exceptions (starts empty)
- `~/.config/omarchy-relaunch/relaunch.lua` — owned loader; registers the boot hook, then loads the rules
- `~/.config/omarchy-relaunch/rules.lua` — generated `o.window` pins
- `~/.config/omarchy-relaunch/disabled` / `skip-once` — boot flags (skip is also in config.json so Save cannot drop it)
- `~/.config/omarchy-relaunch/last-boot.log` / `last-boot.json` — last `relaunch boot` diagnostic
- `~/.config/omarchy-relaunch/last-session.json` — window snapshot, written
  only by `relaunch snapshot`, which the user runs by hand
- `~/.config/omarchy/plugins/io.github.laytonf.relaunch/` — installed QML copy

Do not generate `relaunch.conf` / `windowrulev2`. Pins are Lua only.
`ensure_hooks` and `write_generated` delete a leftover `relaunch.conf` and
any `source = …/relaunch.conf` line in `hyprland.conf`.

`install.sh` copies the engine and plugin files, then runs `ensure-hooks`
(the guarded `dofile(.../relaunch.lua)` in `hyprland.lua`, which is the only
line Relaunch writes outside its own config dir). It does not touch
`hyprland.conf` or `autostart.lua` — not to install, not to clean up, not to
adopt a hand-written `relaunch boot` line. `autostart.lua` is read for the
startup inventory and written by nothing: `autostart_path` has exactly one
caller, `scan_startup`, and that caller only reads.

## Engine CLI

```
relaunch save [--json]                 # capture running layout
relaunch generate [--json]             # rebuild rules
relaunch list [--json]                 # entries + startup inventory + rows + boot
relaunch reload
relaunch boot                          # registered by the owned loader
relaunch import --class CLASS --workspace N
relaunch set-exec --class CLASS --exec CMD | --exec-stdin   # the panel uses --exec-stdin
relaunch drop --class CLASS
relaunch boot-skip | boot-disable | boot-enable
relaunch last-boot [--json] [--open]
relaunch snapshot                      # layout now, for shutdown/boot diffs
relaunch last-session [--json] [--diff]
relaunch uninstall --yes
```

`--json` is the widget contract. Keep `ok`, `error`, `added`, `updated`,
`entries`, `rows`, `startup`, `boot`, `snippetPath`, `configPath` stable.
`Panel.qml` parses that object. A row's `kind` is exactly one of `relaunch`,
`startup` or `running`. There is no `both`: a startup line is listed whether
or not an entry resembles it, so an app on both lists appears on both.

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
- One entry per window class. Capture keeps the first seen (lowest workspace).
  A `class:^(brave-browser)$` rule sends every Brave window to that workspace.
- Match `initialClass`, not `class`. Brave/Electron mutate class after launch.
- A terminal hosting another command (`foot -e cmd`, `omarchy-launch-terminal cmd`)
  is identified by that command, and relaunched with
  `xdg-terminal-exec --app-id=<cmd> -e <cmd...>` so Hyprland gets a distinct
  class. Do not special-case individual wrappers like herdr.
- Hosted argv keeps its argument boundaries. `/proc` reports Omarchy's Disk
  Usage as `foot --app-id=TUI.float -e bash -c 'dua i /'`, where `dua i /` is
  one argument. Quote each element (`printf %q`) instead of joining with
  `"${argv[*]}"`; boot runs the string through `bash -c`, so a flattened join
  re-splits and runs `dua` bare — it prints and exits before the pin applies.
  Keep the `-e`: `xdg-terminal-exec` accepts it as the explicit end of options.
- Never carry an exec string through jq's `@tsv`. It escapes backslashes, and
  a shell-quoted hosted command legitimately contains them; doubling them
  breaks the launch. Use `join("\u001f")` with `IFS=$'\037'`.
- Launch commands: `terminal` → `overrides.json` → `.desktop` (via
  `gio launch <file>`, user `~/.local/share/applications` first, then
  `$XDG_DATA_DIRS`) → cmdline → lowercased class (`guess`).
  `overrides.json` starts empty and only grows when the user saves a
  command. `--json` includes `execSource`, `execOk`, `unverified`, and
  `warnings`.
- Entries carry a `label`: a human-readable display name, resolved at
  `save`/`import` time and stored, never resolved at `list` time. Recomputed
  on recapture so it self-heals; it is not a user field, so a hand-edited
  label is replaced. Tiers, in order: an exec of the exact shape
  `gio launch <file>.desktop` reads `Name=` from that file **whatever
  `execSource` says** — this used to be gated on `execSource == desktop-file`,
  and because editing a launch command in the panel changes the source and not
  the command, `set-exec` relabelled Signal as "gio", the leaf of its own
  launcher; then `terminal` takes the leaf command and looks for a `.desktop`
  whose Exec is a terminal wrap running that leaf (Omarchy's
  `Disk Usage.desktop` maps `dua` → "Disk Usage"), else uses the leaf;
  anything else uses the leaf of the exec; the fallback is `class`.
  **`class` remains the identity and the only lookup key.** The label must
  never key anything and never reaches the generated pins. That is the only
  reason this reverse `.desktop` lookup is acceptable here after being
  rejected for resolving launch commands: a wrong label is cosmetic, a wrong
  exec is not. Ungating the `gio launch` tier does not widen that hole —
  there is no search and nothing to disambiguate, the exec states which file
  to read, and a missing or mistyped path falls through to the leaf.
- Unquote a stored exec before reading a leaf from it. It is `printf %q`
  output, so `bash -c dua\ i\ /` holds `dua i /` as one argument, and naive
  tokenizing yields the leaf `dua\`, which matches nothing. `unquote_argv`
  does this without `eval`, which would run command substitution in a string
  the user can edit in `overrides.json`.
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
- A synthesized `--app-id=<class>` goes through `quote_argv` like the inner
  argv. Boot runs the whole string through `bash -c`, so an app id containing
  a space would split and one containing a metacharacter would execute.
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
- Recapture refreshes workspace and re-heals the exec. A `guess`/`cmdline`
  fallback yields to any resolved value, and a `terminal` or `desktop-file`
  exec is rewritten whenever live resolution disagrees with it — otherwise a
  broken value written by an older engine is sticky forever and reinstalling
  never repairs it. `overrides-table` is the only source the user typed, so it
  is never healed away; `enabled` edits are always preserved.
- Float/tile follows the live window, like workspace. Capture stores `float`
  as a real boolean and recapture refreshes it — it is not a preserved user
  edit. Generated rules must say which they want: `float = true` when true,
  `tile = true` when false, **plus `tag = "-floating-window"` for a tiled
  entry**. `tile = true` alone is not enough: a direct per-class float rule is
  overridden by a later `tile = true`, but a tag-driven one is not, so a
  tagged class comes back floating at 875×600 with the tile rule present.
  Verified on hardware. Silence is not neutral either, because
  `default/hypr/apps/system.lua` tags `TUI.float` (and friends)
  `+floating-window`, so an unqualified pin lets a tiled window come back
  floating at 875×600. `tile` is a first-class rule; Omarchy uses it in
  `default/hypr/apps/browser.lua`. A genuinely absent `float` means
  "unknown" — a legacy entry, or one added by `import` with no window to
  read — and emits neither rule. `relaunch.lua` is loaded from
  `hyprland.lua` after the Omarchy defaults, so these rules win.
  Per-window geometry (center, size) is out of scope: it is not per-class.
- Skip special/negative workspaces (`Workspace.ID < 1`) and empty classes.
- Regex-escape class names in generated `o.window` lines, then Lua-escape
  backslashes so dotted classes (`org.omarchy.agent`) are valid Lua strings.
- Boot placement has three outcomes, not two: `landed`, `misplaced` (a window
  exists on another workspace) and `pending` (no window of that class yet).
  Only `misplaced` is a restore failure. A single immediate sample cannot
  tell the last two apart — LibreOffice and Chromium web apps take tens of
  seconds to map a window, and both were reported `MISPLACED` after restoring
  correctly. `verify_launches` re-samples only the still-pending entries,
  bounded by `RELAUNCH_VERIFY_DEADLINE` / `RELAUNCH_VERIFY_INTERVAL`; this
  runs at boot, so it is a bounded loop, never a watcher. `placed` stays in
  the JSON and is true only for `landed`.
- The `.desktop` index must be warmed in the shell that owns the loop.
  `resolve_launch` runs inside `$(...)`, and a subshell gets a *copy* of
  `_desktop_indexed` and the index arrays, so a cold parent rebuilds the
  whole index once per window and throws it away. That alone was 1.7s of a
  2.2s save.
- Key derivation folds **ASCII only**, under `LC_ALL=C`. `${v,,}` is
  locale-aware Unicode folding while the `tr '[:upper:]' '[:lower:]'` it
  replaced was byte-wise, so under a UTF-8 locale they disagree on any
  multibyte capital — a changed key can collapse formerly distinct entries in
  `DESKTOP_EXEC_BY_*` and let the first-indexed launcher win. The suite pins
  non-ASCII inputs, and pins that the result does not vary with the caller's
  locale.
- Strip `\r` before anything else when parsing a `.desktop` file. Matching a
  section header first means `[Desktop Entry]\r` matches nothing and a CRLF
  file contributes no `Exec`, `Name` or `StartupWMClass`. For a web app that
  is worse than losing the file: it still claims its desktop id and registers
  no launcher, masking a valid lower-priority one.
- Key derivation and the indexing hot path use bash builtins, not
  `printf | tr | tr`, `basename` or `$(...)` around pure-builtin helpers. A
  command substitution forks even when the callee forks nothing, and these
  run per key per `.desktop` file. `save` went from 16.5s to 0.5s on a
  93-file machine; the suite pins `normalize_desktop_key` output so a rewrite
  cannot silently change which file a class resolves to.
- **Never rename onto a user-facing path without resolving symlinks first.**
  A rename replaces whatever sits at the destination, so writing over a
  symlinked `hyprland.lua`, `autostart.lua` or `config.json` destroys the
  link and silently disconnects a dotfiles-managed file. `[[ -f ]]` follows
  the link, so nothing catches it. `resolve_write_target_into` resolves the
  chain and the write lands on the target; the `[[ -L ]]` test is a builtin,
  so the ordinary case costs nothing. A dangling link writes through to its
  named target; an unresolvable one is a hard error, never a silent
  replacement. Shell redirection (`>`, `>>`) preserves an existing symlink,
  so only `mv` destroys one — but redirection still *fails* when the target's
  parent directory is absent, which is why `ensure_file_with` exists and
  creates the resolved target's parent first. Temp files go **beside the resolved target**, never `mktemp`
  in `/tmp`, or the move is cross-filesystem and not atomic either.
- **File modes: preserved for the user's files, enforced for ours.** These
  read as contradictory until you split them by owner. `rewrite_through_link`
  writes `hyprland.lua`, `autostart.lua` and `hyprland.conf` — the user's
  files — and copies the destination's mode onto the temp with
  `chmod --reference`, because a rename does not carry it and a `0444` file
  would come back `0644`. `atomic_write` and `ensure_file_with` write only
  Relaunch's own files, all under the config directory, and those are
  **0600 regardless of what was there before** (`0700` on the directory).
  Preserving there would mean an install predating this kept `0644` forever,
  since nothing else revisits the bits. They are created private, never
  created wide and tightened after: the temp file is renamed into place, so
  its mode becomes the final mode, and a file that exists even briefly at
  `0644` is a file that could be read. `tighten_config_dir` fixes older
  installs on the next `ensure_hooks` — one `stat` over the directory and its
  contents, chmod only for what is wrong, because that runs on the
  `list`/`save` path. The material is not hypothetical: `last-session.json`
  stores window titles, which is the same sensitivity that got the snapshot
  hook removed. Relaunch creates its own directory and everything in it and
  never symlinks any of it; a user who symlinks our files is in an
  unsupported configuration, and no symlink handling belongs on this path.
- **`relaunch boot` runs `bash -c "$exec"`, and that is accepted, not a
  defect.** Launching what the user chose is the entire product. Anything
  able to write `config.json` as this user already has code execution at
  their next login by a dozen easier routes, so no privilege boundary is
  crossed and no sandbox belongs here. It is, however, exactly why
  `config.json` and `overrides.json` refuse to load when they will not parse
  rather than falling back to a default: a parse fallback is a silent edit to
  the list of things this machine will execute at login.
- **Relaunch owns two Lua files, and nothing writes the user's
  `autostart.lua`** — no automatic path and no command. `relaunch.lua` is a stable loader that registers the
  boot hook; `rules.lua` holds the generated `o.window` declarations, loaded
  with `pcall`. The split is fault isolation: a malformed rules file loses
  the pins without losing boot. Boot registration comes **before** the
  disable/skip gate — gate it and a skipped session never registers the
  handler that consumes skip-once, so skip becomes permanent. The command it registers is the **canonical engine path**
  (`${PREFIX:-$HOME/.local}/bin/relaunch`), never `$SELF`: `$SELF` is whichever
  copy is running, so the loader used to be re-pointed at a source checkout the
  moment one ran `list`, and boot silently did nothing once that directory was
  deleted. `$SELF` remains the *source* of the self-install, which now fires
  only from the plugin copy. That path is **shell-quoted first**
  (`printf %q`, because `hl.exec_cmd` word-splits the command) and the
  resulting complete command is **then** Lua-escaped (because it sits in a
  Lua string literal). One layer is not enough; a path with a space needs the
  first and a path with a quote needs the second. `snippetPath` in the
  `--json` contract names `rules.lua`, the generated file.
- `ensure_hooks` order matters: install the loader and `rules.lua` first,
  then point `hyprland.lua` at the loader. `list` calls it without
  regenerating anything, so a bootstrap written before the file it sources
  would source nothing.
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
- Uninstall removes our bootstrap from `hyprland.lua` by **exact match** on
  the marker and on a hook line this script emits verbatim, so there is
  nothing to classify. `hyprland_hook_line` is the line written today;
  `hyprland_hook_lines_superseded` lists the ones released versions wrote, and
  both `ensure_hooks` and uninstall match the whole set. That list is the one
  place a released bootstrap is named: adding to it when the hook text changes
  is what keeps clean removal unconditional and stops `ensure_hooks` appending
  a second loader beside the first. An exact copy of a hook without the marker
  is still removed — leaving it would keep Relaunch loading after uninstall,
  and clean removal is the one guarantee. Teardown order is load-bearing: the
  bootstrap, then the config dir, then the PATH copy, then the plugin copy —
  the plugin folder holds the QML the panel is running from, so it goes last.
- Do not add `_G.__relaunch_loaded`. If globals survive `hyprctl reload` it
  would suppress reloading updated rules.
- Persist with temp-file + rename (`config.json.tmp`, `relaunch.lua.tmp`,
  `rules.lua.tmp`).
- Everything runs as the user. No sudo, no IPC beyond `hyprctl` and the
  `relaunch` script on `PATH`.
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
- **Relaunch never writes `autostart.lua`.** It is read once, by
  `scan_startup`, for the inventory. `autostart_path` has exactly one caller
  and that caller only reads. There is no command, flag or confirmation that
  edits it: `drop-startup`, `ignore` and `unignore` were deleted along with
  the `ignored` list and `import --exec`, which wrote an override for a
  command Relaunch never resolved. Relaunch makes app windows reappear in
  their workspaces after a reboot or crash; it is not an autostart manager.
  If something is an autostart app, Relaunch lists it and never manipulates
  it. Adding any write path here is a scope change, not a feature.
- Inventory only the user's `~/.config/hypr/autostart.lua`. Never list or
  edit packaged Omarchy autostart. Hide any `relaunch` / `omarchy-relaunch`
  hook from every list.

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
- Use `Quickshell.Io.Process` to run `relaunch`. The script must be on `PATH`
  (`~/.local/bin` after `install.sh`).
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
# Engine
./tests/relaunch-test.sh
install -m 0755 ./relaunch ~/.local/bin/relaunch

# Plugin schema (must stay green)
omarchy plugin validate .

# QML (qt6 qmllint; include the shell import path)
/usr/lib/qt6/bin/qmllint -I "$OMARCHY_PATH/shell" BarWidget.qml Panel.qml Overlay.qml

# Local install: script + plugin copy + ensure-hooks
./install.sh
omarchy bar move io.github.laytonf.relaunch --section right   # first time
```

Prefer `./install.sh` over copying files by hand. Once published:

```bash
omarchy plugin add https://github.com/farmall856/omarchy-relaunch.git --enable
```

`omarchy plugin add <repo-url> --enable` is the supported install. The
widget invokes `./relaunch` from the plugin folder (not PATH). First
`list`/`save`/`generate` runs `ensure_hooks`, so the loader, `rules.lua` and
the one `hyprland.lua` bootstrap line get wired without `install.sh`.

## Repo / publish

Published at `github.com/farmall856/omarchy-relaunch` (public). Trunk is
`main`; feature work happens on a branch and lands through a pull request.

Marketplace submit:
https://github.com/HANCORE-linux/omarchy-plugin-marketplace/issues/new?template=submit-plugin.yml

That marketplace repo is someone else's — the account here has `pull` but not
`push`, so submission is fork-and-PR, never a direct push.

`.gitignore` already excludes generated `config.json` (and a leftover
`relaunch.conf` name from older installs). Keep it that way.

The `gh` token on this machine carries `gist, read:org, repo` — **no
`workflow` scope**. Pushing anything under `.github/workflows/` from the CLI
is rejected, so there is no CI and no bot review. Every gate here is manual.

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
asserts that. Do not reintroduce one: if a future feature needs a unit, it
needs its own justification against "No daemon" above, not this leftover.

## Known limitations

- **One workspace per class, and the pin is a standing rule.** The generated
  `o.window` line has no expiry: it applies to every window of that class for
  the whole session, not just the ones `relaunch boot` starts. Verified on
  `omarchy13` — with `brave-browser` pinned to workspace 2, launching Brave
  from workspace 7 opened it on 2; same for `foot`. So two windows of one app
  on two workspaces can be neither restored nor kept: capture records only the
  first seen, and the standing rule would collapse both anyway. Hyprland
  window rules match class, not a window instance, so there is nothing to
  attach a second placement to. This is the ceiling of the approach, not a
  bug — do not "fix" it with per-window rules.
- **Workspace numbers, not screens.** Restore targets workspace numbers.
  Which monitor a workspace lives on is Hyprland's business, and Omarchy
  ships no workspace→monitor binding at all — only manual keybindings
  (`default/hypr/bindings/tiling.lua:34-37`). With a user's own
  workspace→monitor rules, restore follows them; without, placement across
  screens is whatever Hyprland decides. Only single-monitor is verified.
- **Shared generic TUI classes.** Omarchy launches every floating TUI under
  `TUI.float` and every tiled one under `TUI.tile`. One entry per class means
  two different TUIs cannot hold different workspaces — the second capture
  overwrites the first. Do not "fix" this by relaunching under a synthesized
  app-id: `/usr/share/omarchy/default/hypr/apps/system.lua` matches `TUI.float`
  to apply float + center + 875×600, so a renamed class silently loses its
  floating treatment. Same for `terminals.lua` and `TUI.*`.
- **Non-default Chromium profiles.** A user running something other than
  `Default` gets a class this engine does not recognise, so their Omarchy web
  apps fall back to the generic browser cmdline and relaunch as a plain
  browser window. Known and deliberate: the suffix format for other profiles
  has not been verified, and guessing it risks launching the wrong app.
- A `.desktop` file cannot be found from a generic class either — `Disk
  Usage.desktop` has no `StartupWMClass` and its `Name` is "Disk Usage", so
  nothing keys back to `TUI.float`. The hosted-argv path above is what makes
  these apps relaunch correctly, not the `.desktop` index.

## Out of scope unless asked

- Live window tracking / a background daemon
- Per-window (not per-class) restore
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
