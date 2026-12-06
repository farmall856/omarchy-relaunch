# Architecture

## How it fits together

There is no background recorder. `relaunchd` starts on demand over D-Bus and
exits when idle; it watches nothing.

| Piece | Runs as | Role |
|---|---|---|
| `BarWidget.qml`, `Panel.qml`, `Overlay.qml` | user | Bar button, popup, last-boot log. They run the programs below and never call `hyprctl`. |
| `TxnLifecycle.js`, `CoreInstall.js`, `LastBoot.js` | user | Panel logic without QML, so `node --test` runs it: one change to the list, the boot tools' install and setup, the boot notice. |
| `relaunch` (repo root) | user | Shim: runs `/usr/lib/omarchy-relaunch/relaunch`. Without that engine it can only do `uninstall --yes`. |
| `core/crates/relaunch-engine` | user | The `relaunch` engine: list, capture, edits, installing a signed list, boot flags, hooks, uninstall. It signs nothing. |
| `core/crates/relaunchctl` | user, and **root** for `authorize-changes` | One change per process, between the panel (stdin/stdout) and `relaunchd`. As `relaunch authorize-changes`, run by the user through `sudo`, it is root's review: it shows the waiting change on the terminal and answers Yes or No for exactly what it showed. |
| `core/crates/relaunchd` | **root** | The signing service. Parses, validates, diffs and signs a user's list. It opens no path a caller names, writes in no home directory and launches nothing. |
| `core/crates/relaunch-anchor` | user (root-owned file) | At login: verifies `config.json`, then launches and places each entry. |
| `relaunch-core`, `-desktop`, `-shell`, `-sys` | — | Shared: signed format, `.desktop` parsing, quoting, bounded file I/O. |
| `tests/oracle/relaunch` | — | The retired bash engine. Only the differential tests use it. |

A change that can start something new:

1. `relaunch propose` (or `import`, `set-exec`, `set-delays`) prints a proposal
   built on the installed `config.json`. It writes nothing.
2. The panel gives it to `relaunchctl commit`, which calls `Prepare`.
   `relaunchd` returns its own summary and diff, and the panel shows them.
3. On **Authorize**, the panel opens a terminal running
   `sudo relaunch authorize-changes`. `relaunchd` holds the change until root's
   program fetches it (`PendingReview`, root only), shows it in full with the
   check code the panel also shows, and answers (`Decide`, root only) with the
   digest of what it showed. Only that digest can be signed; a No, the
   countdown running out, or a closed window signs nothing.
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
relaunch authorize-changes             # root's review; run through sudo
relaunch boot                          # runs relaunch-anchor boot (the login step)
```

`save` and `generate` are retired and say so. `__`-prefixed probes exist only
in a build with the `fixtures` feature.

`list --json` is the widget contract; keep its fields stable. A row's `kind` is
exactly one of `relaunch`, `startup` or `running`. There is no `both`: an app
on both lists appears on both. Edits reply with `kind: "commit"` (`base`,
`proposalJson`) or `kind: "reduce"` (`reduceJson`), which the panel forwards
unparsed.
