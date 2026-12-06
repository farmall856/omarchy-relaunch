# Capture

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
- **Omarchy web apps are the one sanctioned reverse `.desktop` lookup for a
  launch command.** A Chromium-based browser (Brave, Chrome, Chromium,
  Vivaldi, Edge) encodes an `--app=<url>` window class as
  `<browser>-<host>_<path with / as _>-Default`, and an installed app's as
  `<browser>-<app id>-Default`, which no `StartupWMClass`,
  desktop-file id or `Name` can match, and `/proc` cannot help either:
  Chromium merges the request into its existing process, so a web-app window
  reports the *main browser* argv with no `--app=`. Resolution therefore
  derives the identity **forward** from a launcher's `Exec`, whatever program
  it names: its `--app=URL`, else its first positional `http(s)://` argument,
  or its `--app-id=<id>`; and compares encoded strings exactly. The class is never decoded back into
  a URL — `/` → `_` is lossy, so `/foo/bar` and `/foo_bar` collide. Query and
  fragment are excluded because Chromium discards them; an empty path and `/`
  are already identical at the source. This is a deterministic exception, not
  a licence for other reverse lookups: it reconnects an exact app-mode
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
- Only the `-Default` profile suffix is matched, the form verified on
  hardware. Custom Chromium profiles stay unresolved and keep the cmdline
  fallback and its `unverified` flag. Do not broaden the matcher by guessing
  at suffix formats.
- If any launcher's web-app host cannot be canonicalized (non-ASCII or
  percent-encoded), no web-app window resolves at all: such a host could name
  any identity, so matching stops rather than guess.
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
- Key derivation folds **ASCII only**, whatever the locale. Anything else can
  collapse distinct `.desktop` keys.
- Skip special/negative workspaces (`Workspace.ID < 1`) and empty classes.
- Strip `\r` before anything else when parsing a `.desktop` file. Matching a
  section header first means `[Desktop Entry]\r` matches nothing and a CRLF
  file contributes no `Exec`, `Name` or `StartupWMClass`. For a web app that
  is worse than losing the file: it still claims its desktop id and registers
  no launcher, masking a valid lower-priority one.
- **"Add windows not in Relaunch" only adds.** A window that has a pin by
  `propose::standings` adds nothing, and that pin is kept exactly as it is,
  even if its window has changed or it is disabled. So where a place (window
  class and workspace) has one pin and one window, that window is not new,
  whatever command it runs. Updating pins is "Capture
  open windows". The user decided this (`docs/decisions.md`).
