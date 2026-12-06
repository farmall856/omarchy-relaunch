# Relaunch

An Omarchy shell plugin for Hyprland. It records which apps you have open on
which workspaces, and opens them again in the same places at your next login,
after a reboot or a crash. Each app restores its own content. Relaunch makes
sure the app comes back, on the right workspace.

You click the bar icon, then **Capture open windows**, review the list, and
**Authorize** it. At the next login herdr is back on workspace 1, Brave on 2,
your terminal on 6, or wherever you had them.

The list that runs at login is signed. Nothing starts at login unless you
approved it, as root, in a terminal window.

## Install

Relaunch has two parts: the plugin (the bar widget and its panel), and its
**boot tools**, a root-owned system package called `omarchy-relaunch`.

1. Add the plugin:

   ```sh
   omarchy plugin add https://github.com/farmall856/omarchy-relaunch.git --enable
   ```

2. Click the Relaunch icon in the bar. Until the boot tools are installed the
   panel says **Relaunch needs its boot tools** and offers **Install boot
   tools**.

**Install boot tools** does two things:

1. It opens a terminal window titled "Relaunch: install boot tools" and runs
   `packaging/boot-tools.sh install` from the plugin folder. `sudo` asks for
   your password there, and pacman asks you to confirm. If the window stays open after the install, click
   **I'm done**. **Check again** looks for the package again.
2. It runs `/usr/lib/omarchy-relaunch/relaunch ensure-hooks --anchor`, which
   adds two lines to `~/.config/hypr/hyprland.lua`: the comment
   `-- omarchy-relaunch` and
   `pcall(dofile, "/usr/share/omarchy-relaunch/anchor.lua")`. If this step
   fails the button reads **Finish setup**, and clicking it tries again.

Nothing launches at login until you capture a list and authorize it.

### Where the boot tools come from

The plugin installs only what its own `packaging/boot-tools.pin` names: a
version, the commit it is built from, and the x86_64 release package's file
name, size and SHA-256.

- **x86_64 (the normal case):** the package is downloaded from this
  repository's GitHub release for that version. It is installed only if its
  size and SHA-256 match the pin. If `gh` is signed in, its build attestation
  must also show it was built by this repository's release workflow from the
  pinned commit. Replacing the file on GitHub or moving a tag changes nothing:
  the plugin installs the pinned bytes or nothing. As root, the check is done
  again on a copy in a root-only folder under `/run`, and pacman installs that
  copy.
- **Other architectures, or `packaging/boot-tools.sh install --source`:** the
  package is built on your machine from `packaging/arch/PKGBUILD` at the
  pinned commit. This needs `base-devel`, installs the Rust toolchain for the
  build and removes it afterwards, and takes a few minutes. The build runs as
  you, so it is only as safe as your account. The built package goes through
  the same root check before pacman installs it.

To install by hand, run `packaging/boot-tools.sh install` from the plugin
folder, then `relaunch ensure-hooks --anchor`.

### Updates

A plugin update (`omarchy plugin update`) brings a newer pin. The panel's
**Boot tools ·** line shows the installed version, or **development install**
for a build pacman does not own.

- **Check for updates** compares the installed version with the pin. It needs
  no password, no terminal and no network. If the pin is newer it offers
  **Update**, which runs `packaging/boot-tools.sh update` in a terminal.
- **Reinstall** asks first, then runs `packaging/boot-tools.sh reinstall` in a
  terminal. Use it for damaged files or a half-finished update.

### From a checkout

Install the boot tools first (`packaging/boot-tools.sh install`), then run
`./install.sh`. It refuses to run until the root-owned files are in place. It
installs the plugin folder, puts a `relaunch` shim in `~/.local/bin` (or
`$PREFIX/bin`), runs `relaunch ensure-hooks --anchor`, and asks the shell to
rescan plugins.

### Requirements

- Omarchy with Hyprland and `uwsm`.
- `pacman`, `sudo`, `curl`, `sha256sum` and `xdg-terminal-exec` (which opens
  every terminal window). `base-devel` only for a source build. `gh` is
  optional. The package pulls in `polkit`, `systemd` and `dbus`.

## First use

1. Open your apps on the workspaces where you want them at login.
2. Click the Relaunch icon in the bar.
3. Click **Capture open windows**.
4. Read the **Authorize launch changes** card, then click **Authorize**.
5. Confirm in the terminal window that opens (see
   [Authorizing a change](#authorizing-a-change)).

At the next login Relaunch starts the apps and moves each window to its
workspace.

## The panel

The panel is titled **relaunch**. The **?** icon next to the title opens this
README on GitHub. Every icon names itself when you hover over it. The **Boot
tools ·** line is described under [Updates](#updates), and **Remove relaunch
permanently**, at the bottom, under [Uninstall](#uninstall).

### Capture

- **Capture open windows** ("Replaces the boot list with the apps open now.")
  builds a new list from the open windows. If that would remove pinned apps
  that are not open, the panel asks first, with **Replace** and **Keep them**.
- **Add windows not in Relaunch** ("Keeps every app already in the list as it
  is.") adds open apps that are not on the list yet.

Both open the **Authorize launch changes** card. Its first line is the check
code. Then it reads "Relaunch will open these N apps at login:" ("this app"
for one, "no apps" for none), lists any it "will no longer open", and lists each app with its workspace, marked
*(new)*, or *(changed: ...)* with what changed (such as *command*, *folder*,
*workspace* or *now floating*). The exact change is under **Details**. A hint
says which click the change belongs to, for example "Approve only if you just
clicked Capture open windows." If you did not just do that, click **Cancel**.

A pin is one app on one workspace running one command. Windows with the same
class, workspace and command are merged into one pin, and the card says so:
"1 open window was an identical duplicate and merged: ..." or "N open windows
were identical duplicates and merged: ...".

### Boot list

Under **Boot list (N)** (or **No apps on the boot list yet**) is one box per
workspace, titled **Workspace 1**, **Workspace 2**, and so on. Each app is one
line with two icons:

- **View or edit launch command** (rocket) opens the row. It shows the
  window class, the launch command and `folder:` with the working folder. Edit
  the command and click **Save** or press Enter. `Esc` closes the row and
  discards the edit. A new command is reviewed and authorized like a capture,
  and it resets the app's folder to your home folder.
- **Remove** (trash can) takes the app off the list at once. It needs no
  password and no review.

Kinds of row:

- **(command line)** after a name: the command came from the window's own
  process, or was guessed from its class, not read from an installed app
  launcher. That is normal for a terminal
  or a script.
- **Read-only command:** when a command cannot be shown as text you could
  type, the field is read-only and there is no **Save**.
- **Command not found:** the row is drawn in the urgent colour, opens by
  itself, and says "Launch command not found. Type the command that starts
  this app."
- **Failed at the last boot:** the row is drawn in the urgent colour, opens by
  itself, and says "Didn't open at the last boot: <why>. Fix the command
  below, or remove this app." The mark goes away once the command changes.
- **Dimmed:** the pin is disabled and does not launch. Capture adds a window
  this way when it cannot trust the window's own command line (an XWayland
  window, or one from a sandbox or container), and the panel cannot enable it.

### WINDOWS NOT IN RELAUNCH

Open windows that the list does not cover, one line each, such as
`ws 3  ·  Files`. Nothing here starts at login. The box is hidden when every
open window is on the list.

- **+** (**Add to relaunch on workspace N**) adds that window where it is,
  after review and Authorize.
- A line ending "same command as the window above" is an identical duplicate of an
  earlier line on the same workspace. It can still be added.
- A dimmed line with no **+** is unsupported, for one of these reasons:
  - "unsupported: no process reported for this window"
  - "unsupported: no verifiable launch command"
  - "unsupported: on a special workspace"
  - "unsupported: Relaunch is at its entry limit"

### STARTUP APPS

The entries in your `autostart.lua`. These do start at login, which is why
they are listed apart from the windows above. The box is read-only. Relaunch
reads `autostart.lua` and never writes it. The box is hidden when there are no
entries.

### RELAUNCH ON BOOT

The first line says **Runs on boot.**, **Will skip the next boot only.** or
**Disabled until you re-enable it.**

- **Skip next boot**, **Disable until re-enabled** and **Enable on boot**: see
  [Boot flags](#boot-flags).
- **Wait before (ms)** and **Wait after (ms)**: delays for apps that could
  race each other at login. Apps that run the same program, or whose window
  classes start with the same word (a browser and its web apps), are started
  one after another. Other apps start side by side. **Wait before** is waited
  before each round of launches, **Wait after** between rounds (at least
  250 ms). Each takes 0 to 60000 ms. Change a value, then click **Apply
  delays**, which is reviewed and authorized.
- **Last boot log · ...** sums up the last login, for example
  `Last boot log · 5 of 6 placed · 2026-10-24 09:31:02+10:00`.
- "N apps didn't open at the last boot:" lists each failed app, why, and its
  command.
- **View last boot log** opens the full report in a fullscreen overlay. `Esc`
  closes it.

**Restore last saved list.** If a signed change was lost before it was saved
(the panel or the session died in between), the boot section says "Your last
change did not finish saving and was lost, so nothing will launch at login.
Restore your last saved list to fix it: ..." and shows a **Restore last saved
list** chip. Until you use it, adding windows and editing are refused. It
saves your last saved list again, unchanged, after review and Authorize. The
review shows every app as added.

### Limits

- At most 256 pins.
- At most 64 apps changed in one authorization. A larger change is refused.
- Delays from 0 to 60000 ms.
- A command of at most 4096 bytes.

## Authorizing a change

**Authorize** closes the panel, so the terminal window gets the keyboard, and
opens a terminal window titled "Relaunch: authorize changes". `sudo` asks for
your password with the prompt "Authorize Relaunch Changes:".

Root's program then fetches the waiting change from the signing service and
shows it:

- the title, then the check code. The panel's card shows the same code. If
  they differ, answer No.
- a summary line such as `1 changed, 2 new, 0 removed, 4 unchanged`.
- under CHANGES, each change marked `+ NEW`, `~ CHANGED` or `- REMOVED`, with
  *was* and *now* for each changed field.
- under UNCHANGED, the other apps.

Commands and folders read exactly as in the panel's edit field. Press `d` to
show every signed field of every app, and `d` again to go back. The Up and
Down arrows, `j`, `k`, PgUp, PgDn and Space scroll.

**No** is selected first. `y`, the Left and Right arrows or Tab select an
answer, and Enter submits it. Keys count only after 1 second with no typing, once
the list is on screen; after that, `n`, `q` or Esc answer No without Enter. So the end of a password
typed after a fingerprint prompt cannot answer by accident.

A countdown shows how long the service still waits:
`Confirm changes?  Time left: m:ss  (then nothing is signed)`. At zero nothing is signed and the
panel says "Time ran out before the change was confirmed, so nothing was
changed. Try again."

The service signs only the list whose digest root's program showed you. A
change swapped in after you looked is refused. The panel reopens with the
result, and a desktop notification says it too.

## Boot

At login, the line in `hyprland.lua` loads the root-owned
`/usr/share/omarchy-relaunch/anchor.lua`, which registers the root-owned
verifier `relaunch-anchor` to run at startup. It:

1. Checks the list's signature. If that fails, nothing launches.
2. Checks the boot flags.
3. Starts each enabled pin. Each pin has a private launcher file. The verifier
   reads it once and checks that its SHA-256, command and folder are the
   signed ones. It starts the command directly, never through `gio` or
   `gtk-launch`, under `uwsm-app --`, as Omarchy's own launchers do.
4. Moves each new window of that app to its workspace, tiled or floating as
   captured. Only windows that were not open before the launch are moved. No
   window rule is left behind.

Relaunch never starts itself. A pin that would is recorded as `failed` with
`not launched: it would start Relaunch again`.

### The boot log

**View last boot log** shows `~/.config/omarchy-relaunch/last-boot.log`. For
example:

```
relaunch boot  2026-10-24T09:31:02+10:00
outcome: launched
placed:  3 of 5 (2 did not open; see below)
delays:  0 ms before, 250 ms after

launches:
  ws 1  herdr  started  pid=3011  placed  herdr
  ws 2  Brave  started  pid=3020  placed  brave
  ws 3  Files  started  pid=4120  NO-SHOW (no window appeared; the command exited with status 0, so it may have handed off to another process that showed no window)  nautilus --gapplication-service
  ws 4  Calc  verify-failed  pid=-  libreoffice --calc  (launcher-changed)
  ws 9  Brave  reused  pid=3020  placed  brave
```

The `placed:` line notes how many "did not open", were "not matched to a
window" or are "on another workspace". A `reason:` line follows when there is
one.

**Outcome**

| `outcome:` | Meaning | `reason:` |
|---|---|---|
| `landed` | Every app started and its window was placed. | |
| `launched` | The list was launched, but not every window was placed, or an app did not start. Also used for a list with no enabled apps. | Only when the window list could not be read: `the window list could not be read before launching, so only a window of a launched process was placed` |
| `unverified` | The list could not be verified. Nothing launched. | The check that failed, such as `no config.json` or `public.json uid mismatch`, or a signature error. |
| `schema-upgrade-needed` | The list was saved by an older Relaunch. Nothing launched. | `this list was saved by an older Relaunch; save it again to launch it` |
| `disabled` | The disable flag is set. Nothing launched. | `disabled flag present` |
| `skipped` | The skip flag was set. Nothing launched, and the flag is cleared. | `skip-once consumed; the next boot launches again` |

The signature is checked before the flags, so a list that fails to verify is
`unverified` even when a flag is set.

**Each app's line** is `ws N  <name>  <status>  pid=<pid>`, then where its
window went, then the command, then the error in parentheses if it did not
start.

| Status | Meaning | What to do |
|---|---|---|
| `started` | The command was started. | Read where its window went. |
| `reused` | Nothing was launched. An earlier pin with the same command had already opened another window of the app, and that window was used. The pid is the earlier process's. | Nothing. See [Apps that restore themselves](#apps-that-restore-themselves). |
| `not_found` | The program is not installed or not on your `PATH`. The error reads `command not found: ...`. | Install it, or [change the command](#change-an-apps-launch-command). |
| `failed` | It could not start, or exited at once (`process exited immediately`). | Run the command in a terminal to see why. |
| `verify-failed` | Its launcher does not match what you signed. The error names the check, such as `launcher-changed`. | Capture and authorize the app again. |

| Where the window went | Meaning | What to do |
|---|---|---|
| `placed` | The window is on its workspace. | Nothing. |
| `MISPLACED on ws N` | The window ended on workspace N. `MISPLACED` alone means it could not be moved. | Look for a window rule, or the app itself, moving it. |
| `NO-SHOW (...)` | No window of that app appeared, or one opened and then closed. The parentheses say which, and how the process ended. | The command may not open a window: [change it](#change-an-apps-launch-command). |
| `UNMATCHED (...)` | The window list could not be read before launching, so only a window from the launched process could be taken, and none came from it. | Nothing. If it happens every boot, check that `hyprctl clients` works at login. |
| `CLASS NOW <class>` | Added after the above: the window was found by its process, under a different class from the pin's. | Nothing, unless it is misplaced. |

An app that is not on the list, or is disabled, has no line.

## Boot flags

**Skip next boot**, **Disable until re-enabled** and **Enable on boot** write
or delete two plain files, `skip-once` and `disabled`, in
`~/.config/omarchy-relaunch/`. They are not signed and need no password. They
can only stop the whole boot or allow it again. They cannot add or change an
app.

- **Skip next boot:** the next login whose list verifies launches nothing,
  and that clears the flag. While it is set, the chip reads **Enable on boot**.
- **Disable until re-enabled:** no login launches anything until you click
  **Enable on boot**.
- **Enable on boot:** removes both flags. The signed list runs again at the
  next login.

## Apps that restore themselves

Some apps reopen their own windows at startup. Browsers are the common case:
after an unclean shutdown, which a reboot usually is, a browser may restore
its previous session.

When two pins have the same window class, the same command and the same
folder (two Brave windows, both `brave`), Relaunch starts the app once. Before
it starts the next one, it checks whether the first process has already
opened another window of that app, such as one restored from the session. If
it has, that window goes to the next pin's workspace, nothing more is
launched, and the log shows `reused`.

- **Windows are assigned in the order they appear, not by content.** The
  window you had on workspace 9 may come back on workspace 2, and the other
  way round.
- **Only an identical command is reused.** A pin with another command, folder,
  profile or URL is always launched.
- **A restored window that appears after its pin was launched** is not taken
  back. You get an extra window.
- **Any window of that app counts.** A short-lived window, such as a profile
  picker, can be taken for the pin. When it closes, the pin shows as
  `NO-SHOW`.
- **No reuse when the window list cannot be read** at login.

A web app or PWA window that the browser restores has a different window
class, and Relaunch cannot see it coming. Relaunch never closes a window it
did not open. If you get two of one, remove that app from the list and let
the browser restore it.

## Security

Relaunch starts programs as you at every login, so a change that could start
something new needs your password and your Yes in root's review.

- **What is signed:** the whole boot list. For each pin: every field,
  including its window class, workspace, tiled or floating, name, command,
  folder, whether it is enabled, and its launcher file's path and SHA-256.
  Also the two delays. The signing key is in
  `/var/lib/omarchy-relaunch/<uid>/signing.key`, readable only by root. The
  verifier checks the signature before it starts anything.
- **Who approves:** you, as root, in the terminal review described above,
  after `sudo` asks for your password. Capturing, adding a window, changing a
  command, changing the delays and restoring the last saved list all go
  through it.
- **What needs no review:** a change that only removes pins (**Remove**) is
  signed without a prompt.
  The boot flags are not signed at all.
- **Polkit** is used only to remove your signing key, when you uninstall.
- **Editing breaks the list, on purpose.** A launcher file changed after you
  authorized it is refused at login (`verify-failed`). A hand-edited
  `config.json` no longer verifies, and the boot is `unverified`.
- **Only your own windows are trusted.** A window's own command line is used
  only for a native Wayland window whose process runs as you, in your own
  mount, user and PID namespaces. A command running inside a terminal is used
  only if your own shell started it. Other windows at most get an installed
  app launcher's command, added disabled.

**Known limits.** These were accepted as outside the threat model:

- A program already running as you can control the terminal where you
  confirm. It could draw a different list, press Yes itself, or read your
  `sudo` password as you type it. Such a program could also edit
  `hyprland.lua` directly. Without such a program, what root's review shows
  is exactly what is signed.
- **Install boot tools** and **Finish setup** edit `hyprland.lua` (two lines)
  without an Authorize. The boot flags change without one too.

## Files

**Written for you**, in `~/.config/omarchy-relaunch/` (or
`$XDG_CONFIG_HOME/omarchy-relaunch/`). The folder is mode 0700 and its files
0600.

| File | What it is |
|---|---|
| `config.json` | The signed boot list. Do not edit it: an edited list does not verify, and nothing launches. |
| `launchers/relauncher-<id>.desktop` | One private launcher per pin, bound by its SHA-256. |
| `disabled`, `skip-once` | The boot flags. |
| `last-boot.json`, `last-boot.log` | The last login's report. |
| `overrides.json` | Created as `{}` by setup. It affects only the source label `list` shows for a command. Boot never reads it. If it is not a JSON object, the panel shows `parse overrides: <path>`. |
| `rules.lua` | An inspection copy. Nothing loads it. |
| `last-session.json` | Only when you run `relaunch snapshot`. |

In `~/.config/hypr/hyprland.lua`, setup adds the comment `-- omarchy-relaunch`
and the line `pcall(dofile, "/usr/share/omarchy-relaunch/anchor.lua")`.

**Created by the signing service**, root-owned:
`/var/lib/omarchy-relaunch/<uid>/signing.key` (0600) and `public.json`.

**Installed by the package**, root-owned:

- `/usr/lib/omarchy-relaunch/`: `relaunchd` (the signing service),
  `relaunch-anchor` (the login verifier), `relaunch` (the engine the panel
  runs) and `relaunchctl` (the panel's client for the service).
- `/usr/bin/relaunch`, a link to `/usr/lib/omarchy-relaunch/relaunch`.
- `/usr/share/omarchy-relaunch/anchor.lua`, the login loader.
- `/usr/share/dbus-1/system-services/io.github.laytonf.Relaunch1.service` and
  `/usr/share/dbus-1/system.d/io.github.laytonf.Relaunch1.conf`.
- `/usr/lib/systemd/system/relaunchd.service`. The service starts on demand
  over D-Bus and exits after 30 seconds idle.
- `/usr/share/polkit-1/actions/io.github.laytonf.relaunch.policy` and
  `/usr/share/polkit-1/rules.d/00-io.github.laytonf.relaunch.rules`.
- Licenses in `/usr/share/licenses/omarchy-relaunch/`.

**Installed by `install.sh`**, as you:

- `~/.local/bin/relaunch` (or `$PREFIX/bin/relaunch`), a shim that hands
  over to `/usr/lib/omarchy-relaunch/relaunch`. Without the package it can
  only run `uninstall --yes`.
- The plugin folder `~/.config/omarchy/plugins/io.github.laytonf.relaunch/`:
  the QML and JavaScript files, `manifest.json`, the same `relaunch` shim, and
  `packaging/` (`boot-tools.sh`, `boot-tools.pin`, `arch/PKGBUILD`,
  `arch/omarchy-relaunch.install`).

## Troubleshooting

Start with **View last boot log**, and see [The boot log](#the-boot-log).

### Change an app's launch command

1. Open the panel and find the app in its **Workspace** box.
2. Click **View or edit launch command**.
3. Type a command that opens the window, then click **Save** or press Enter.
4. Review the **Authorize launch changes** card and click **Authorize**.

Type the command as you would in a terminal. Plain words are run directly.
Anything that needs a shell (pipes, `&&`, `~`, variables) is run through
`bash -c`. The folder is reset to your home folder.

Typical fixes:

- **An app that came back as a background service (`NO-SHOW`).** Some apps
  run a hidden service process, and an older capture may have recorded it.
  Use the command that opens a window, such as `nautilus --new-window` for
  Files.
- **A terminal that came back empty.** Name the command after the terminal's
  own option: `foot -e btop`, or with an app id of its own,
  `foot --app-id=btop -e btop`.
- **A web app.** Use its launcher's command, for example
  `omarchy-launch-webapp https://maps.google.com`.

### Other problems

- **An app never gets on the list.** Its row in **WINDOWS NOT IN RELAUNCH**
  is dimmed with an "unsupported" reason. For "no verifiable launch command",
  start the app from its launcher, or with a command line of its own, and
  capture again.
- **Two of an app where you had one.** The app reopened its own window. See
  [Apps that restore themselves](#apps-that-restore-themselves), and remove
  that app from the list.
- **Nothing launched, and the log says `unverified`.** Capture and authorize
  again.
- **The panel says your last change was lost.** Click **Restore last saved
  list**.
- **"Another Relaunch change is open."** Finish or cancel it, or wait 3
  minutes, then try again.
- **A pin comes back floating.** Omarchy can set a workspace to floating
  mode, and then floats every window there. Switch that workspace back to
  tiling.
- **More than one monitor.** Relaunch restores workspace numbers, not
  screens. Which monitor shows a workspace follows your Hyprland rules.
- **What is inside a window** is up to each app. A terminal comes back
  running its command, not its scrollback.

How Relaunch chooses a window's launch command is described in
[docs/design/capture.md](docs/design/capture.md).

`relaunch snapshot` records the windows open now. `relaunch last-session
--diff` compares that snapshot with the windows open now, and names the last
boot's time and outcome. Only `relaunch last-session` (with or without `--diff`) reads the
snapshot.

The overlay's empty state suggests `relaunch boot`. That command runs the
boot now: it launches the signed list in your current session.

## Uninstall

Click **Remove relaunch permanently**. It changes to **Confirm removing
relaunch** for 4 seconds; click it again. Polkit asks you to authenticate
(password or fingerprint) before your signing key is removed. If you decline, nothing is removed.

Then Relaunch removes, for your account:

- the two lines in `hyprland.lua`,
- `~/.config/omarchy-relaunch/`,
- `~/.local/bin/relaunch`, if it is the Relaunch shim,
- the plugin folder.

A notification says "Removed for your account." If pacman installed the boot
tools, a terminal window then asks whether to remove the package too. Removing
the package deletes the Relaunch signing keys of **every** user of the
computer. Updating it does not. Your `autostart.lua` is not touched.

From a terminal, the same removal is:

```sh
relaunch uninstall --yes
```

If the package was removed first, `relaunch` went with it. The copy in the
plugin folder still removes your files and the lines in `hyprland.lua`:

```sh
~/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch uninstall --yes
```

It refuses, and removes nothing, while `/var/lib/omarchy-relaunch/<uid>`
still exists. It tells you to run `sudo rm -rf` on that folder first. Other
users keep their own files and lines until they remove them too. Without the
package, the line does nothing.

To remove the package by hand: `sudo pacman -Rns omarchy-relaunch`.

`omarchy plugin remove io.github.laytonf.relaunch --yes` removes only the
plugin folder. It leaves the lines in `hyprland.lua`, the config folder and
the key.

## License

MIT. See [LICENSE](LICENSE).
