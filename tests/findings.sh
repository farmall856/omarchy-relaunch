#!/usr/bin/env bash
# Reproductions of open findings (docs/bug-inventory.md) that are not Rust
# tests. Each asserts the CORRECT behaviour, so each fails until its fix
# lands; then it moves into the normal suite. Not part of the gate.
# Exit 1 while any finding still reproduces.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
W="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$ROOT/tests/lib/isolate.sh"
isolate "$W"
trap isolate_cleanup EXIT
open=0
finding() { printf '%-4s %s: %s\n' "$1" "$2" "$3"; [[ "$2" == fixed ]] || open=1; }

# A marketplace install after the package was removed: the plugin dir holds
# the shim, nothing put `relaunch` on PATH, and the engine is gone. The shim
# copy names no real path, so nothing outside the root can be reached.
marketplace() { # marketplace <dir>: a fresh home with the plugin and the login line
  local h="$1/home" plugin
  plugin="$h/.config/omarchy/plugins/io.github.laytonf.relaunch"
  mkdir -p "$plugin" "$h/.config/hypr" "$h/.config/omarchy-relaunch"
  sed -e 's|^ENGINE=/usr/lib/omarchy-relaunch/relaunch$|ENGINE=/nonexistent/relaunch-findings|' \
    -e 's|^STATE=/var/lib/omarchy-relaunch$|STATE=/nonexistent/relaunch-findings-state|' \
    "$ROOT/relaunch" >"$plugin/relaunch"
  chmod +x "$plugin/relaunch"
  grep -q '^ENGINE=/nonexistent/' "$plugin/relaunch" || { echo "the shim copy names a real engine" >&2; exit 2; }
  printf '%s\n' 'require("x")' '-- omarchy-relaunch' 'pcall(dofile, "/usr/share/omarchy-relaunch/anchor.lua")' \
    >"$h/.config/hypr/hyprland.lua"
  : >"$h/.config/omarchy-relaunch/config.json"
}
in_home() { # in_home <dir> <cmd...>: run with HOME and XDG_CONFIG_HOME in <dir>
  local d="$1"; shift
  env HOME="$d/home" XDG_CONFIG_HOME="$d/home/.config" "$@"
}

# B1a: the panel removes the user's part with `uninstall --yes --json`.
mkdir -p "$W/b1a"; marketplace "$W/b1a"
rc=0
in_home "$W/b1a" "$W/b1a/home/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch" \
  uninstall --yes --json >/dev/null 2>&1 || rc=$?
if [[ "$rc" == 0 && ! -e "$W/b1a/home/.config/omarchy-relaunch" ]]; then
  finding B1a fixed "the panel's uninstall works without the engine"
else
  finding B1a open "the panel's 'uninstall --yes --json' without the engine exits $rc and leaves the config"
fi

# B1b: the command README and post_remove give, on a PATH without the package.
mkdir -p "$W/b1b/path"; marketplace "$W/b1b"
for f in /usr/bin/*; do
  case "${f##*/}" in relaunch*) ;; *) ln -s "$f" "$W/b1b/path/${f##*/}" ;; esac
done
rc=0
in_home "$W/b1b" env PATH="$W/b1b/home/.local/bin:$W/b1b/path" bash -c 'relaunch uninstall --yes' >/dev/null 2>&1 || rc=$?
if [[ "$rc" == 0 && ! -e "$W/b1b/home/.config/omarchy-relaunch" ]]; then
  finding B1b fixed "'relaunch uninstall --yes' works after the package is removed"
else
  finding B1b open "'relaunch uninstall --yes' after the package is removed exits $rc (no relaunch on PATH)"
fi

exit "$open"
