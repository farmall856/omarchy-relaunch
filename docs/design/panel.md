# Panel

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

- **There is no correlation between entries and startup lines.** Earlier
  versions stored `startupKeys` on each entry so `o.launch_on_start("brave")`
  could be matched to a saved `brave-browser` entry and merged into a single
  `kind: both` row. That existed only to hang the "Delete startup config"
  action off the merged state. With no such action the correlation earns
  nothing, so it is gone: entries and startup lines are listed independently,
  and an app on both lists simply appears on both. Both fields are read as
  unknown keys in an old config and dropped by the next write.
