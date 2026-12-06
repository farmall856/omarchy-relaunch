# Files and removal

- **Never rename onto a user-facing path without resolving symlinks first**, or
  a dotfiles-managed link is destroyed. Temp files go beside the resolved
  target. Use the writers in `relaunch-sys`. Relaunch's own report files are
  the exception: whatever is at their name is replaced, never followed.
- **File modes: preserved for the user's files, enforced for ours** (files
  0600, the config directory 0700). Ours are created private, never tightened
  afterwards; `ensure-hooks` fixes older installs.
- A `config.json` that does not parse is an error, never an empty list.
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
- Only `relaunchd` runs as root on its own. The panel uses `sudo` only in a
  terminal the user can see: to change the package, and to run root's review
  of a change (`relaunch authorize-changes`), which reads the terminal and
  writes nothing.
- Inventory only the user's `~/.config/hypr/autostart.lua`. Never list or
  edit packaged Omarchy autostart. Hide Relaunch's own hook from every list.
