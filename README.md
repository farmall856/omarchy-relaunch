# Relaunch

An Omarchy Quattro bar widget that records which apps you have open on which
workspaces, and opens them again in the same places after a reboot or crash.
Each app restores its own context; Relaunch makes sure it comes back, in the
right place.

Click the bar icon, **Capture open windows**, review the list, **Authorize**.
On the next login herdr is back on workspace 1, Brave on 2, your terminal on 6
— wherever you had them.

## How it works

Nothing runs in the background and nothing samples your windows. Relaunch acts
only when you click something in its panel, and once at login. The one system
service, the signing authority `relaunchd`, is started on demand over D-Bus
when the panel asks it to sign, and exits once it has been idle for 30 seconds.

1. **Capture.** The panel's engine (a Rust binary from the boot tools package)
   reads the open windows from `hyprctl clients -j` and works out the command
   that opens each one (see [How a launch command is found](#how-a-launch-command-is-found)).
   The result is a *proposed* boot list: one pin per app per workspace.
2. **Review and Authorize.** The panel shows what will open at login. When
   you click **Authorize**, a terminal window opens, `sudo` asks for your
   password, and root's own review shows the change in full. Answer **Yes**
   there and the Relaunch service signs exactly that list with a key only it
   can use. See [Authorization and security](#authorization-and-security).
3. **Login.** One line in `hyprland.lua` loads a root-owned loader, which runs
   the root-owned verifier, `relaunch-anchor`. It checks the list's signature
   and then starts each enabled pin. Each pin has its own private launcher
   file. The anchor reads that file once, checks that its SHA-256 is the
   signed one and that its command and working directory are exactly the
   signed ones, and starts that command directly — never through a shell,
   `gio` or `gtk-launch` — under `uwsm-app --`. That is how Omarchy's own
   launchers start apps, so restored apps land in the session's
   `app-graphical.slice` like anything else you open.
4. **Placement.** As each new window appears, the anchor recognises it (a
   window address that was not there before, with the pin's window class)
   and moves it to its workspace, tiled or floating as captured. Nothing
   stays behind as a window rule: windows you open later are not touched.

**Relaunch never writes your `autostart.lua`.** It reads it, to show you what
else starts at login, and that is all.

## Install

Relaunch comes in two parts: the bar widget, from the Omarchy plugin
marketplace, and its **boot tools**, a small root-owned system package
(`omarchy-relaunch`) that the widget installs for you.

```sh
omarchy plugin add https://github.com/farmall856/omarchy-relaunch.git --enable
```

Open the widget. Until the boot tools are installed it says **Relaunch needs
its boot tools**, explains what they are, and offers **Install boot tools**.
This is a one-time setup that asks for your password.

> **Helper package required.** Relaunch restores apps at login through a small
> root-owned system package, `omarchy-relaunch` (the "boot tools"): a
> signing authority that signs only what you confirm as root, a login-time verifier that runs only a
> signature-verified launch list, a D-Bus activation file, and a systemd unit.
> The panel installs it for you, or install it yourself with
> `packaging/boot-tools.sh install` from the plugin folder and then
> `relaunch ensure-hooks --anchor` (which wires the login step into
> `hyprland.lua`). The plugin never changes your config without an explicit
> Authorize.

### Where the boot tools come from

The plugin installs only what its own files name. `packaging/boot-tools.pin`
holds one version of the package: the commit it is built from, and, for
x86_64, the release package's file name, size and SHA-256.

- **x86_64:** the package is downloaded from this repository's GitHub release
  for that version. It is installed only if its size and SHA-256 are the
  pinned ones. When `gh` is signed in, its build attestation must also show it
  was built by this repository's release workflow from the pinned commit. If
  someone replaces the file on GitHub or moves a tag, nothing changes: the
  plugin installs the pinned bytes or nothing. No signing key is involved.
  The download sits in a folder you can write, so the check is repeated as
  root, on a copy in a root-only folder under `/run`, and pacman installs
  that copy.
- **Any other architecture** (aarch64), or `packaging/boot-tools.sh install
  --source`: the package is built on your machine from
  `packaging/arch/PKGBUILD`, whose source is the pinned commit. This needs
  `base-devel`, installs the Rust toolchain for the build and removes it
  afterwards, and takes a few minutes. The package is hashed as soon as the
  build finishes and installed through the same root check as a release
  package. The build itself runs as you, so it is only as safe as your account.

Either way pacman asks for your password in a terminal window. The plugin
itself never elevates.

**Install boot tools** runs exactly two fixed commands:

1. `packaging/boot-tools.sh install` in a terminal window, as above. If the
   terminal outlives the install, click **I'm done**; **Check again** looks
   for the package again.
2. Once the package's files are in place,
   `/usr/lib/omarchy-relaunch/relaunch ensure-hooks --anchor`, which adds the
   one login line to `~/.config/hypr/hyprland.lua`. Running it again changes
   nothing. If this step fails the button reads **Finish setup** and retries
   it.

Nothing launches at login until you capture a layout and Authorize it.

### Updates

A new version of the boot tools arrives with a plugin update
(`omarchy plugin update`), which brings a newer pin. The panel's **Boot
tools ·** line shows the installed version, or **development install** for a
build that pacman does not own, which the panel cannot manage. Its buttons
each run in a terminal window that asks for your password, except the update
check:

- **Check for updates** compares the installed version with the one this
  plugin pins (no password, no terminal, no network), and offers **Update**
  (`packaging/boot-tools.sh update`) when the pin is newer.
- **Reinstall** installs the pinned version again
  (`packaging/boot-tools.sh reinstall`), for damaged files or a half-finished
  update. It asks first.

To remove the package, see [Remove](#remove).

From a checkout instead, `./install.sh` installs the plugin folder and wires
the same login line. Install the boot tools first with
`packaging/boot-tools.sh install`.

### Dependencies

- **Omarchy / Hyprland**, with `uwsm` (Omarchy's session manager).
- **pacman** and **curl** for the boot tools; **base-devel** only for a
  source build.
- **sudo**, to confirm changes; **polkit** (for removal), **systemd** and
  **dbus**: pulled in by the `omarchy-relaunch` package.
- A Nerd Font in the bar (Omarchy default) for the widget glyph.

## Usage

1. Arrange your apps across workspaces the way you want them at login.
2. Click the Relaunch icon in the bar.
3. Click one of the two capture buttons:
   - **Capture open windows**: replaces the boot list with the apps open now.
     If that would remove pinned apps that aren't open, the panel asks first
     (**Replace** / **Keep them**).
   - **Add windows not in Relaunch**: adds open apps that aren't in the boot list yet, and
     changes nothing already in it. To update an app that is, use **Capture
     open windows**, which replaces the whole list.
4. The **Authorize launch changes** card shows what will open at login
   ("Relaunch will open these N apps at login:", each with its workspace,
   marked *(new)*, or *(changed: …)* with what changed, such as *folder* or
   *now floating*), with the exact change under **Details**.
   Click **Authorize** and confirm in the Relaunch window that opens, or
   **Cancel**.

The panel is titled **relaunch**, with a **?** icon on the same line that
opens this README. Below the capture buttons the panel is a series of bordered
boxes, each titled on its top border. Every icon names itself on hover.

### The boot list

Under a **Boot list (N)** heading (or **No apps on the boot list yet**) comes
one box per workspace, titled **Workspace 1**, **Workspace 2**, and so on,
holding the apps pinned there. Each app is one line: its name, then two icons.
A name followed by **(command line)** was captured from the window's own
command line rather than from an installed app launcher. That is normal for a
terminal or a script, not a warning.

- **Rocket** (**View or edit launch command**): opens the row. It shows the
  window class the pin matches, and an editable launch-command field with a
  **Save** button. Hover text becomes **Hide launch command**; `Esc` closes
  the row and discards the edit. Saving a new command is reviewed and
  authorized like a capture. See [Change an app's launch command](#change-an-apps-launch-command).
- **Trash can** (**Remove**): removes that app from the boot list. Removing
  only stops a launch, so it needs no password.

An app whose launch command cannot be found on your system is drawn in the
urgent colour and opens its row by itself, with **Launch command not found.
Type the command that starts this app.**

### WINDOWS NOT IN RELAUNCH

Windows open right now that the boot list does not cover, one line each, with
the workspace each is on (`ws 3 · Files`). Nothing in this box starts at
login: close the window and its line goes with it.

- **+** (**Add to relaunch on workspace N**): adds that window to the boot
  list where it is, after the same review and Authorize.

The box is hidden when every open window is already on the list.

### STARTUP APPS

The entries in your `autostart.lua`. These *do* start at login, which is why
they are kept apart from the windows above. The list is read-only: Relaunch is
not an autostart manager and never writes `autostart.lua`. The box is there so
that when something you did not expect turns up at login, you can see where it
came from. An app on both lists appears on both; the box is hidden when
`autostart.lua` has no entries.

### RELAUNCH ON BOOT

Boot policy, launch timing and the last-boot report. The first line says
**Runs on boot.**, **Will skip the next boot only.** or **Disabled until you
re-enable it.**

- **Skip next boot**: the next login launches nothing, then clears itself.
  While it is set the chip reads **Enable on boot**.
- **Disable until re-enabled**: stays off across reboots until you click
  **Enable on boot**.
- **Wait before (ms)** / **Wait after (ms)**: delays around each launch of
  apps that could race each other (a browser and its web apps, or two windows
  of one terminal). Different apps start side by side. Change a value, then
  **Apply delays**, which is reviewed and authorized.
- **Last boot log · …**: a one-line summary of the last login (for example
  `· 5 of 6 placed · 2026-10-24 09:31:02`).
- **View last boot log**: opens the full report in a fullscreen overlay. See
  [Troubleshooting](#troubleshooting-an-app-didnt-come-back).

None of these flags needs a password: they can only launch less, never more.

### Boot tools

The installed version and its **Check for updates** / **Update** and
**Reinstall** buttons. See [Install](#install).

### Remove relaunch permanently

Centred on its own at the bottom. Click once and it reads **Confirm removing
relaunch**; click again and confirm the password prompt. See [Remove](#remove).

### Session snapshot (manual, diagnostic)

Answers "what did I have before, and what actually came back?" Nothing else
reads it, and nothing in capture, authorization or boot depends on it.

```sh
relaunch snapshot              # record the open windows right now
relaunch last-session --diff   # compare that snapshot with the last boot
```

It is only ever written when you run it.

## Authorization and security

Relaunch starts programs as you at every login, so it treats its boot list as
something only you can approve.

- **Nothing unsigned launches.** A capture only *proposes* a boot list. The
  list that runs at login is the one you reviewed and authorized: it is signed
  with a per-user key, and the anchor verifies that signature before it
  starts anything. If the signature does not verify, nothing launches.
- **You approve every expansion.** Capturing, adding a window, changing a
  launch command and changing the delays each open the **Authorize launch
  changes** card, with the full change under **Details**. The panel's hint
  says which click it belongs to (for example *Approve only if you just
  clicked Capture open windows.*); if you did not just do that, **Cancel**.
- **Root shows you what it will sign.** **Authorize** opens a floating
  terminal window, *Authorize Relaunch Changes*, where `sudo` asks for your
  password. Root's program then fetches the waiting change from the service
  and shows it: the check code (the panel's card shows the same code; if they
  differ, answer No), a summary line, every change first with *was* and
  *now*, then the unchanged apps. Commands and folders read exactly as in
  the panel's edit field. **d** shows every signed field of every app.
  Select **Yes** with **y**, the arrows or Tab, then press Enter; **n**,
  **q** or Esc answers No at once. **No** is selected first. Keys count only
  once you have stopped typing for a second after the list appears, so the
  end of a password typed past a fingerprint prompt cannot answer. A countdown shows how long the service
  still waits; at zero nothing is signed and the panel says time ran out.
  The service signs only the list whose digest root's program showed, so a
  change swapped in after you looked is refused. **Authorize** closes the
  panel so the window gets the keyboard, and the panel reopens with the
  result, with a notification.
- **Reducing needs no password.** **Remove**, **Skip next boot**, **Disable
  until re-enabled** and **Enable on boot** can only make less start, so they
  apply without a prompt.
- **Editing a launcher breaks it, on purpose.** Each pin's launcher is a
  private file whose SHA-256 is part of the signed list. A launcher changed
  after you authorized it is refused at login (`verify-failed`), and so is a
  hand-edited `config.json` (its signature no longer matches). The way to
  change a command is the panel, which asks you to authorize the new one.
- **Only your own windows are eligible.** A window can be captured only if it
  is a native Wayland window whose process runs on the host as you: in your
  own mount, user and PID namespaces. XWayland windows and windows from
  sandboxes or containers are never captured from their own command line,
  because a sandboxed program can rewrite its command line to anything. At
  most they get an installed system app launcher, proposed disabled. A
  command running inside a terminal is captured only when it was started by
  your own host shell.
- **Why the boot tools run as root.** The signing key lives in
  `/var/lib/omarchy-relaunch/<uid>/` where only root can read it. Nothing new
  can be added to your boot list without your password and your Yes, in
  root's own review of the exact change. That cannot protect you from
  approving a change you did not check. Changes that only remove or
  turn off apps are signed without a prompt. The service is `relaunchd`. The
  verifier and its loader are root-owned too, so nothing running as you can
  replace them.
- **Complete removal.** Every file Relaunch writes can be removed, and
  **Remove relaunch permanently** leaves Hyprland as it found it. See
  [Remove](#remove).

## Troubleshooting: an app didn't come back

Open the panel, then **View last boot log**. The top lines give the overall
outcome; then each launch is one line:

```
  ws 3  Files  started  pid=4120  NO-SHOW (no window)  /usr/bin/nautilus --gapplication-service
```

The workspace, the app, how its start went, then where its window ended up,
then the command that ran.

**Overall outcome**

| `outcome:` | Meaning | What to do |
|---|---|---|
| `landed` | Every app started and was placed. | Nothing. |
| `launched` | Everything started, but not every window was placed. | Read the app lines. |
| `unverified` | The boot list's signature did not verify. Nothing launched. | **Capture open windows** and **Authorize** again. |
| `schema-upgrade-needed` | The list was saved by an older Relaunch. | Capture and Authorize again. |
| `disabled` / `skipped` | A boot flag was set. | **Enable on boot** if you didn't mean it. |

**One app's line**

| On the line | Meaning | What to do |
|---|---|---|
| `placed` | Its window came up and was moved to its workspace. | Nothing. |
| `reused … placed` | Nothing was launched for this pin: the same app, started earlier in this login with the identical command, had already reopened a window of its own, and that window was moved here. The `pid` is that earlier process's. | Nothing. See [Apps that restore themselves](#apps-that-restore-themselves). |
| `MISPLACED on ws N` | Its window came up, but ended on workspace N. | Look for a window rule of yours, or the app itself, moving it. |
| `NO-SHOW (no window)` | The command ran, but no window of that app appeared. | The captured command does not open a window: [change it](#change-an-apps-launch-command). |
| `UNMATCHED (…)` | The window list could not be read before launching, so Relaunch only moved a window opened by the very process it started, and none was. Any window the app opened was left where it opened. | Nothing to change; the next boot tries again. If it happens every boot, check `hyprctl clients` works at login. |
| `verify-failed (…)` | Its launcher no longer matches what you signed. | Capture and Authorize again. |
| `not_found (command not found: …)` | The program is not installed, or not on your `PATH`. | Install it, or [change the command](#change-an-apps-launch-command). |
| `failed (…)` | It could not start, or exited at once. | Run the command in a terminal to see why. |
| *(not in the log)* | It is not on the boot list, or it is disabled. | Capture it, or use **+** in **WINDOWS NOT IN RELAUNCH**. |

### Change an app's launch command

1. Open the panel and find the app in its **Workspace** box.
2. Click its **rocket** icon. The row opens with the current command in the
   field.
3. Replace it with a command that opens the window, then click **Save** (or
   press Enter).
4. Review the **Authorize launch changes** card and click **Authorize**.

The field takes a command line as you would type it in a terminal. Plain
words are run directly; anything that needs a shell (pipes, `&&`, `~`,
variables) is run through `bash -c`.

Typical fixes:

- **An app that came back as a background service (`NO-SHOW`).** Some apps
  run a hidden service process, and that is what was captured. Use the
  command that opens a window, the one its own launcher uses: for Files,
  `nautilus --new-window`. (Current Relaunch already avoids the GApplication
  service case; this is the fix for an older capture.)
- **A terminal that came back empty.** Name the command after the terminal's
  own option: `foot -e btop`, or with an app id of its own,
  `foot --app-id=btop -e btop`.
- **A web app.** Use its launcher's command, for example
  `omarchy-launch-webapp https://maps.google.com`.
- **A row in the urgent colour.** Its command was not found: type one that
  is, **Save**, **Authorize**.

**An app that never gets on the list.** If Relaunch cannot find a command it
can trust for a window, it does not propose one: its row in **WINDOWS NOT IN
RELAUNCH** has no **+**, and is dimmed with *unsupported: no verifiable launch
command*. Start the app from its launcher (or with a
command line of its own) and capture again.

**Two identical windows.** Windows with the same class, workspace and command
are one pin; the review says *N open windows were identical duplicates and
merged*. To keep both, put them on different workspaces, or give one a
command of its own (for a terminal, a different `--app-id` or command).

**Two of an app where you had one.** Some apps reopen their own windows; see
[Apps that restore themselves](#apps-that-restore-themselves). Remove that app
from the boot list.

## How a launch command is found

For each window, two candidates are weighed. No application is named or
special-cased.

- **D**: the installed app launcher (`.desktop` file) that claims the window's
  class: by `StartupWMClass`, its file name, a web-app identity, or its
  `Name`. Its `Exec` line, with field codes like `%U` dropped. An app whose
  launcher is D-Bus activated still has a plain `Exec` (`nautilus
  --new-window`), and that is what is used. A `Terminal=true` launcher gives
  none.
- **P**: the command line of the window's own process, after walking past
  helper subprocesses (anything with `--type=`).

P is the window's command when it runs the same program as D, or when there
is no D. It is kept whole, with its flags and its working directory. P is not
used when its words were overwritten (Chromium and Electron do this), when its
process also owns a window of another app, or when it is a GApplication
background service (`--gapplication-service`, which opens no window). Then D
is used. With neither, the window is an unsigned guess, shown but never
proposed.

A **terminal** whose own command line names nothing to run is looked inside:
if a command is running in its foreground, the pin is the terminal running that
command (`foot -e btop`, in that command's directory); otherwise the bare
terminal, in its shell's current directory. Terminals are recognised by their launcher's
`Categories=TerminalEmulator`, never by name. This includes programs the kernel
hides from you, such as btop (which carries file capabilities), provided your
own host shell started them.

**Web apps** are matched to their launcher by the web-app identity in their
window class, so each one gets its own launch command.

## Files

Per user, in `~/.config/omarchy-relaunch/`:

- `config.json`: the signed boot list. Do not edit it: an edited list no
  longer verifies, and nothing launches.
- `launchers/relauncher-<id>.desktop`: one private launcher per pin, bound by
  its SHA-256.
- `disabled`, `skip-once`: the boot flags.
- `last-boot.json`, `last-boot.log`: the last login's report.
- `last-session.json`: only when you run `relaunch snapshot`.
- `rules.lua`: an inspection copy; nothing loads it.

Root-owned: the signing key and public key in
`/var/lib/omarchy-relaunch/<uid>/`, and the boot tools in
`/usr/lib/omarchy-relaunch/` and `/usr/share/omarchy-relaunch/`. In your
`hyprland.lua`, Relaunch adds one line that loads the root-owned
`anchor.lua`.

## Remove

**Remove relaunch permanently**, then **Confirm removing
relaunch**, then the password prompt. That deletes your signing key and signed
state, removes the line from `hyprland.lua`, `~/.config/omarchy-relaunch/`,
and the plugin folder. If pacman installed the boot tools, a terminal then
asks whether to remove that package too. Removing the package deletes the
Relaunch signing keys of **every** user of the computer; updating it does not.
Your `autostart.lua` is not touched,
because Relaunch never wrote to it.

Complete removal is the one thing Relaunch promises unconditionally: every file
it writes is removable, and after an uninstall Hyprland is left as it was
found.

Or from a terminal:

```sh
relaunch uninstall --yes
```

If the package was removed first, `relaunch` went with it; the copy in the
plugin folder still removes your files and the line in `hyprland.lua`:

```sh
~/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch uninstall --yes
```

Each other user who set up Relaunch keeps their own files and that line until
they run it too. Without the package, the line
does nothing.

`omarchy plugin remove io.github.laytonf.relaunch --yes` removes only the
plugin folder; it does not take out the login line, the config or the key.

## Limits

### Same app, several windows

A pin is one app, on one workspace, running one command. Windows of one app
on *different* workspaces are separate pins and each comes back on its own
workspace. Windows identical in all three are merged into one pin (the review
says so). Placement moves only the windows a login opened, so a window you
open later goes wherever Hyprland puts it.

### Apps that restore themselves

Some applications reopen their own windows at startup, independently of
Relaunch. Browsers are the common case: after an unclean shutdown — which a
reboot usually is — Brave restores its previous session, including any web
app or PWA window it had open. Relaunch launches the same web app from its
pin, and you end up with two.

When the same app is pinned more than once with the identical command (two
Brave windows, both `brave`), Relaunch starts it once. Before starting it for
the next pin, Relaunch checks whether that first process has already opened
another window of the app, such as one restored from the browser's session.
If it has, that window goes to the next pin's workspace and nothing more is
launched; the boot log shows the pin as `reused`. Launching again would only
hand off to the running browser and open an extra empty window on whatever
workspace has focus.

- **Which window goes where follows the order they appear, not their
  content.** Relaunch cannot tell two restored Brave windows apart, so the
  one you had on workspace 9 may come back on workspace 2 and the other way
  round.
- **Only an identical command is reused.** A pin whose command or folder
  differs (`brave --new-window`, another profile, a URL) is always launched.
- **A restored window that appears only after its pin was launched** is not
  taken back; you get the extra window as before.
- **Any window of that app counts.** If the earlier launch first opens a
  short-lived window of the same class (a profile picker, a sign-in dialog),
  that window is taken for the pin and nothing more is launched; when it
  closes, the pin shows as `no-show`. Open the app yourself after login.

A web app or PWA window that the browser restores is a different app class,
and Relaunch cannot see it coming: at login the browser has not restored
anything yet, and Relaunch never closes a window it did not open. If you get
two of one, remove that app from the boot list and let the browser restore it.

### Omarchy's floating workspaces

Omarchy can set a workspace to *floating* mode (its workspace-layout toggle,
saved in `~/.local/state/omarchy/workspace-layouts/`). Omarchy floats every
window on such a workspace, whatever Relaunch did, so a pin captured as
tiled comes back floating there. That is Omarchy's setting, not a Relaunch
fault: switch the workspace back to tiling to get tiled windows.

### A program running as you can answer the review

Signing a change takes a terminal window where `sudo` asks for your password
and Relaunch shows the change for you to confirm. A program already running as
your user can control that terminal: it can read the password as you type it,
draw a different list, or press Yes itself. Relaunch does not defend against
that, and is not meant to: such a program can already change your Hyprland
configuration directly, or start anything at login without Relaunch, and with
your password it can become root anyway. What the review does protect
against is a change that is not what it looks like: what you confirm is
exactly what is signed.

### Multiple monitors

Relaunch restores apps to workspace **numbers**, not to screens. Which monitor
a workspace is on is Hyprland's business. With your own workspace→monitor
rules, restore follows them; without them, your apps still come back on the
right workspace numbers, but which screen shows them is whatever Hyprland
decides. Only single-monitor use has been verified.

### In-app state

Relaunch reopens windows; what is inside them is up to each app. A terminal
comes back running the command it was running, not its scrollback. Lean on the
app's own session restore (tmux, herdr, the browser) for that.

## License

MIT. See [LICENSE](LICENSE).
