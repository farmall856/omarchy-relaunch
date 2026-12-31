// The boot-tools install flow (design: install-boot-tools-button-design.md)
// and its lifecycle once installed (boot-tools-lifecycle-buttons-design.md),
// kept out of Panel.qml so it runs under node --test. Panel.qml owns the
// processes; this owns what they mean.
//
// The panel works only once the root-owned system package (`omarchy-relaunch`)
// is installed and its login step is wired into hyprland.lua. Phases:
//   "checking"   the first probe is out; the normal panel shows meanwhile
//   "missing"    the core is not installed: the explainer and the button
//   "installing" the package install runs in a visible terminal
//   "wiring"     the core is in; `ensure-hooks --anchor` runs
//   "unwired"    the core is in but its login line is not (wiring failed, or
//                was never done): the button wires it
//   "ready"      the normal panel, with the Boot tools section
// From "ready", the lifecycle (the normal panel stays up throughout):
//   "checking-updates" the headless update check runs
//   "update-available" the plugin pins a newer version than the installed
//                one: the Update action
//   "updating" / "reinstalling"
//                the package change runs in a visible terminal, then the
//                login step is wired again
// Removing the package is not offered here: it would leave this user's files
// behind. "Remove relaunch permanently" removes those, then offers it.
//
// Only a probe of the installed files decides a terminal's attempt: a terminal
// exits 0 even when the user aborted the build, so its exit is never the
// result. The probe reports the files (core), the pacman version and a stamp
// of relaunchd's file (new on every reinstall): an update is done when the
// version changed, a reinstall when the stamp did.
//
// fx = { probe(op), spawnInstall(op), spawnManage(op, kind), checkUpdates(op),
//        spawnWire(op), ready(), render(s) }; kind is "update" or "reinstall".
// Every reply carries the op it was started under; one from an op that is no
// longer current (a straggling terminal, a probe overtaken by a newer one) is
// ignored, so nothing fires twice.

function create(fx) {
  var s = {
    phase: "checking",
    // Whether pacman, a terminal launcher and the plugin's boot-tools script
    // are here: the button can install only through them.
    canInstall: false,
    message: "",
    isError: false,
    op: 0,
    probing: false,
    // The install terminal has exited (this op); a failed probe now means the
    // install did not happen.
    installEnded: false,
    // From the last probe: the installed package's version (null when pacman
    // does not own the files: a development install) and relaunchd's stamp.
    version: null,
    stamp: null,
    // { from, to } while "update-available".
    update: null,
    // "reinstall" while the panel asks first; "" otherwise.
    confirm: "",
    // The version and stamp when a package change started.
    before: null,
    // What the wiring follows: "install", "update" or "reinstall".
    wiredFor: "install",
    // The panel opened: once this probe finds the package ready, the offline
    // update check follows by itself, so a new version shows without a click.
    wantUpdates: false,
    // The running update check was started by the panel, not by the user: an
    // up-to-date answer then says nothing.
    autoCheck: false
  }

  // The terminal phases, and what each runs.
  var TERMINAL = { installing: "install", updating: "update", reinstalling: "reinstall" }

  function render() {
    fx.render(s)
  }

  function busy() {
    return s.probing || TERMINAL.hasOwnProperty(s.phase) || s.phase === "wiring" ||
      s.phase === "checking-updates"
  }

  // The lifecycle acts on a package pacman installed, from the ready panel.
  function manageable() {
    return (s.phase === "ready" || s.phase === "update-available") && !busy()
  }

  function ready(text, isError) {
    s.phase = "ready"
    s.update = null
    s.message = text || ""
    s.isError = !!isError
  }

  var NOT_A_PACKAGE = "These boot tools were not installed by pacman (a development install), so Relaunch can't update or reinstall them here."

  // Start a package change in the terminal.
  function manage(kind, phase, text) {
    s.op += 1
    s.phase = phase
    s.confirm = ""
    s.installEnded = false
    s.before = { version: s.version, stamp: s.stamp }
    s.message = text
    s.isError = false
    fx.spawnManage(s.op, kind)
  }

  // Whether this probe shows the package change done.
  function changed(kind, r) {
    if (!r.core) return false
    if (kind === "update") return !!r.version && r.version !== s.before.version
    return !!r.stamp && r.stamp !== s.before.stamp
  }

  function startUpdateCheck(auto) {
    s.op += 1
    s.autoCheck = auto
    s.phase = "checking-updates"
    s.confirm = ""
    if (!auto) s.message = "Checking for a newer version…"
    s.isError = false
    fx.checkUpdates(s.op)
    render()
  }

  function probe() {
    s.probing = true
    fx.probe(s.op)
  }

  function wire(why) {
    s.wiredFor = why || "install"
    s.op += 1
    s.phase = "wiring"
    s.message = "Wiring the login step into your Hyprland config…"
    s.isError = false
    fx.spawnWire(s.op)
  }

  function missing(text, isError) {
    s.phase = "missing"
    s.update = null
    s.message = text || ""
    s.isError = !!isError
  }

  return {
    state: s,

    // Probe on panel open, and from "Check again". While installing it is the
    // user saying the terminal is done: a failed probe then ends the attempt.
    // Nothing while a probe is out or the wiring runs.
    // opts.updates: the panel opened. Then the update check follows the probe,
    // and a terminal still open is only looked at, as poll() does: reopening
    // the panel is not the user saying the terminal is done.
    check: function (opts) {
      if (s.probing || s.phase === "wiring" || s.phase === "checking-updates") return false
      var opened = !!(opts && opts.updates)
      var inTerminal = TERMINAL.hasOwnProperty(s.phase)
      if (inTerminal && !opened) s.installEnded = true
      s.wantUpdates = opened && !inTerminal
      probe()
      render()
      return true
    },

    // r = { core: bool, wired: bool, canInstall: bool, version: string|null,
    // stamp: string|null }; wired is whether hyprland.lua has the login line.
    // r = { failed: true } when the probe never finished: nothing is known, so
    // nothing changes but the message.
    probeEnded: function (op, r) {
      if (op !== s.op || !s.probing) return
      s.probing = false
      var auto = s.wantUpdates
      s.wantUpdates = false
      if (r && r.failed) {
        s.message = "Could not check the boot tools: the check did not finish. Use Check again, or reopen the panel."
        s.isError = true
        render()
        return
      }
      s.canInstall = !!(r && r.canInstall)
      var core = !!(r && r.core)
      s.version = core && r.version ? String(r.version) : null
      s.stamp = core && r.stamp ? String(r.stamp) : null
      var kind = TERMINAL[s.phase]
      if (kind && kind !== "install") {
        var rr = { core: core, version: s.version, stamp: s.stamp }
        if (changed(kind, rr)) {
          wire(kind)
        } else if (s.installEnded) {
          if (!core)
            missing("The boot tools are no longer installed: the " + kind + " did not finish. Install them again.", true)
          else ready("The " + kind + " did not finish; see the terminal window, then try again.", true)
        }
        render()
        return
      }
      if (s.phase === "installing") {
        if (core) wire()
        else if (s.installEnded)
          missing("The boot tools are still not installed. The install did not finish; see the terminal window, then try again.", true)
      } else if (core) {
        // Found already installed when the panel opened: nothing to do. Found
        // after the user asked for the install (Check again, once a detached
        // terminal finished): the wiring is still owed.
        if (s.phase === "missing") wire()
        else if (r.wired === false && s.phase !== "unwired") {
          // Never set up for this user, or the line has since gone: nothing
          // would launch at login. The user's config is edited only on a click.
          s.phase = "unwired"
          s.update = null
          s.confirm = ""
          s.message = "The boot tools are installed, but the line that starts Relaunch at login is not in your hyprland.lua. Nothing launches until you finish setup."
          s.isError = true
        } else if (r.wired === true && s.phase === "unwired") ready("", false)
        else if (s.phase === "checking") s.phase = "ready"
      } else if (s.phase !== "missing") {
        missing("", false)
      }
      // A known update that this probe no longer bears out (upgraded outside
      // the panel, or now a development install) is dropped; the check on
      // open then asks again.
      if (s.phase === "update-available" && (!s.version || !s.update || s.version !== s.update.from))
        ready("", false)
      if (auto && s.phase === "ready" && s.version && !s.isError) {
        startUpdateCheck(true)
        return
      }
      render()
    },

    // The button. In "missing" it installs; in "unwired" it retries the wiring.
    install: function () {
      if (busy()) return false
      if (s.phase === "unwired") {
        wire()
        render()
        return true
      }
      if (s.phase !== "missing") return false
      if (!s.canInstall) {
        missing("Relaunch can't install its boot tools here: it needs pacman, a terminal and the plugin's packaging/boot-tools.sh. See the README to install the omarchy-relaunch package yourself.", true)
        render()
        return false
      }
      s.op += 1
      s.phase = "installing"
      s.installEnded = false
      s.message = "Installing in the terminal window. Enter your password there when asked."
      s.isError = false
      fx.spawnInstall(s.op)
      render()
      return true
    },

    // While the terminal is open, a probe now and then: it notices the install
    // even if the terminal handed off to a running instance and exited early.
    poll: function () {
      if (!TERMINAL.hasOwnProperty(s.phase) || s.probing) return
      probe()
      render()
    },

    // r = { started: bool, stillOpen: bool }. The terminal closed, never
    // opened, or could not open because the last attempt's is still open.
    installEnded: function (op, r) {
      if (op !== s.op || !TERMINAL.hasOwnProperty(s.phase)) return
      var back = s.phase === "installing" ? missing : ready
      if (r && r.stillOpen) {
        back("The terminal window from the last attempt is still open. Finish or close it, then try again.", true)
        render()
        return
      }
      if (!r || !r.started) {
        back("Could not open a terminal to run the " + TERMINAL[s.phase] + ".", true)
        render()
        return
      }
      s.installEnded = true
      if (!s.probing) probe()
      render()
    },

    // r = { started, exitCode, stderr }
    wireEnded: function (op, r) {
      if (op !== s.op || s.phase !== "wiring") return
      if (r && r.started && r.exitCode === 0) {
        ready(s.wiredFor === "update" ? "Boot tools updated to " + s.version + "."
          : s.wiredFor === "reinstall" ? "Boot tools reinstalled."
          : "Boot tools installed. Capture a layout and it will restore at login.", false)
        fx.ready()
      } else {
        s.phase = "unwired"
        s.update = null
        var why = r && r.stderr ? String(r.stderr) : (r && r.started ? "exit " + r.exitCode : "could not run it")
        s.message = "The boot tools are installed, but wiring the login step failed (" + why + "). Try again."
        s.isError = true
      }
      render()
    },

    // Check for Updates: headless (no terminal, no password).
    checkUpdates: function () {
      if (!manageable()) return false
      if (!s.version) {
        ready(NOT_A_PACKAGE, false)
        render()
        return false
      }
      startUpdateCheck(false)
      return true
    },

    // r = { result: "newer"|"current"|"notpkg"|"badpin", installed, latest }:
    // latest is the version this plugin pins.
    updatesChecked: function (op, r) {
      if (op !== s.op || s.phase !== "checking-updates") return
      var res = r && r.result
      if (res === "newer") {
        s.phase = "update-available"
        s.update = { from: String(r.installed), to: String(r.latest) }
        s.message = "Update available: " + s.update.from + " → " + s.update.to
        s.isError = false
      } else if (res === "current") {
        ready(s.autoCheck ? "" : "Up to date (" + String(r.installed) + ").", false)
      } else if (res === "notpkg") {
        ready(s.autoCheck ? "" : NOT_A_PACKAGE, false)
      } else if (res === "badpin") {
        ready("This plugin's boot tools pin is unreadable. Reinstall or update the plugin.", true)
      } else {
        ready("The update check failed.", true)
      }
      render()
    },

    // Update: only once a check found a newer version.
    update: function () {
      if (s.phase !== "update-available" || !s.version || busy()) return false
      manage("update", "updating", "Updating in the terminal window. Enter your password there when asked.")
      render()
      return true
    },

    // Reinstall asks first (confirm / cancelConfirm).
    requestReinstall: function () {
      if (!manageable()) return false
      if (!s.version) {
        ready(NOT_A_PACKAGE, false)
        render()
        return false
      }
      if (!s.canInstall) {
        ready("This needs pacman, a terminal and the plugin's packaging/boot-tools.sh.", true)
        render()
        return false
      }
      s.confirm = "reinstall"
      render()
      return true
    },
    confirm: function () {
      if (s.confirm === "" || !manageable()) return false
      manage("reinstall", "reinstalling", "Reinstalling in the terminal window. Enter your password there when asked.")
      render()
      return true
    },
    cancelConfirm: function () {
      if (s.confirm === "") return
      s.confirm = ""
      render()
    },

    // A normal command found the engine missing: show the install surface.
    engineMissing: function () {
      if ((s.phase !== "ready" && s.phase !== "update-available") || busy()) return
      s.phase = "checking"
      probe()
      render()
    }
  }
}

if (typeof module !== "undefined") module.exports = { create: create }
