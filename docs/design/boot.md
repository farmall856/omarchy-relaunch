# Boot and placement

- Boot never starts Relaunch itself. The test is whether the command runs
  Relaunch, not whether it mentions it, and a refused entry is in the boot log.
- Float/tile follows the live window, like workspace. An absent `float` means
  "unknown" and changes nothing.
- Placement is launch-and-move: boot moves only windows that were not there
  before. There are no window rules, so a window opened later is not affected.
  The waits are bounded; nothing keeps watching after boot.
- **`relaunch boot` has no once-guard.** There is no lock, no completion
  marker, no runtime-dir validation and no `--force`; boot simply runs. The
  guard existed to survive a second registration — a hand-written
  `o.exec_on_start("relaunch boot")`, a doubled `dofile` of the loader, a
  half-finished migration — and every one of those is a hand-edited config,
  which the promises above put out of scope. It was deleted in full, along
  with its tests. Do not reintroduce it, and do not replace it with something
  smaller that does the same job.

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
