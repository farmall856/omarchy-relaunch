#!/usr/bin/env bash
# The real install.sh, black-box, over the release binaries placed where the
# system package puts them. `unshare -rm` maps us to root in a private mount
# namespace with /usr/lib and /usr/share overlaid on scratch directories and a
# private tmpfs on each core directory (an installed package's own copy is not
# ours to replace), so the core is root-owned in there while the real /usr
# never changes; HOME is a sandbox. Proves what install.sh leaves on the login path: the anchor line,
# no legacy loader, rules.lua an inspection copy -- and that it refuses, writing
# nothing, while any part of the core is missing or not root-owned.
#
#   tests/install-test.sh [release-dir]   (default core/target/release)
set -euo pipefail
# Never the installed client: a suite names its own stand-in.
unset RELAUNCH_RELAUNCHCTL

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REL="$(realpath "${1:-$ROOT/core/target/release}")"
ANCHOR_LUA=/usr/share/omarchy-relaunch/anchor.lua
fail() { printf 'FAIL: %s\n' "$1" >&2; exit 1; }
for b in relaunch relaunchctl relaunch-anchor; do
  [[ -x "$REL/$b" ]] || fail "$REL/$b is missing (cargo build --release)"
done
WORKDIR="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/isolate.sh"
isolate "$WORKDIR"
trap isolate_cleanup EXIT

LEGACY_HOOK='local _c = os.getenv("XDG_CONFIG_HOME"); if _c == nil or _c == "" then _c = os.getenv("HOME") .. "/.config" end; local _rl = _c .. "/omarchy-relaunch/relaunch.lua"; local _f = io.open(_rl); if _f then _f:close(); dofile(_rl) end'

# Run inside the namespace: mount the overlays, install the core as the
# package would, apply one fault, run install.sh as a fresh login would.
cat >"$WORKDIR/inner.sh" <<'EOF'
set -euo pipefail
S="$1" REL="$2" ROOT="$3" FAULT="$4"
# Keep overlayfs upperdir/workdir on a private tmpfs so the test works inside
# containers whose root filesystem is already overlayfs.
mkdir -p "$S/ov"
mount -t tmpfs -o mode=0755 tmpfs "$S/ov"
for d in lib share; do
  mkdir -p "$S/ov/$d-up" "$S/ov/$d-work"; chmod 0755 "$S/ov/$d-up"
  mount -t overlay overlay -o "lowerdir=/usr/$d,upperdir=$S/ov/$d-up,workdir=$S/ov/$d-work" "/usr/$d"
  mkdir -p "/usr/$d/omarchy-relaunch"
  mount -t tmpfs -o mode=0755 tmpfs "/usr/$d/omarchy-relaunch"
done
for b in relaunch relaunchctl relaunch-anchor; do
  install -m 0755 "$REL/$b" "/usr/lib/omarchy-relaunch/$b"
done
install -m 0644 "$ROOT/packaging/lua/anchor.lua" /usr/share/omarchy-relaunch/anchor.lua
case "$FAULT" in
  none) ;;
  no-anchor-lua) rm /usr/share/omarchy-relaunch/anchor.lua ;;
  anchor-lua-writable) chmod 0664 /usr/share/omarchy-relaunch/anchor.lua ;;
  anchor-dir-writable) chmod 0775 /usr/share/omarchy-relaunch ;;
  anchor-lua-symlink) mv /usr/share/omarchy-relaunch/anchor.lua /usr/share/omarchy-relaunch/real.lua
    ln -s real.lua /usr/share/omarchy-relaunch/anchor.lua ;;
  no-relaunch-anchor) rm /usr/lib/omarchy-relaunch/relaunch-anchor ;;
  lib-dir-writable) chmod 0775 /usr/lib/omarchy-relaunch ;;
  *) echo "unknown fault $FAULT" >&2; exit 2 ;;
esac
rc=0
env -i DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent HOME="$S/home" PATH=/usr/bin:/bin bash "$ROOT/install.sh" >"$S/out" 2>&1 || rc=$?
echo "$rc" >"$S/rc"
(cd /usr && find lib/omarchy-relaunch share/omarchy-relaunch -mindepth 1 | sort | tr '\n' ' ') >"$S/core"
(cd "$S/ov" && find lib-up share-up -mindepth 1 | { grep -vxE '(lib|share)-up/omarchy-relaunch' || true; } | sort | tr '\n' ' ') >"$S/extra"
EOF

# scenario <name> <fault>: a fresh namespace over a home holding a legacy install.
scenario() {
  S="$WORKDIR/$1"; H="$S/home"
  mkdir -p "$H/.config/hypr" "$H/.config/omarchy-relaunch"
  printf '%s\n' 'require("hypr.autostart")' '-- omarchy-relaunch' "$LEGACY_HOOK" >"$H/.config/hypr/hyprland.lua"
  printf 'o.exec_on_start("touch %s/pwned")\n' "$S" >"$H/.config/omarchy-relaunch/relaunch.lua"
  printf 'o.window("x", {})\n' >"$H/.config/omarchy-relaunch/rules.lua"
  (cd "$H" && find . -printf '%p %s\n' | sort) >"$S/home.before"
  cp "$H/.config/hypr/hyprland.lua" "$S/hyprland.before"
  unshare -rm bash "$WORKDIR/inner.sh" "$S" "$REL" "$ROOT" "$2" || fail "$1: the namespace run failed"
}
unchanged() { # the refused run wrote nothing in HOME
  (cd "$H" && find . -printf '%p %s\n' | sort) | cmp -s - "$S/home.before" \
    || fail "$1: a refused install.sh changed HOME: $(cd "$H" && find . | sort | diff "$S/home.before" - | head -5)"
  cmp -s "$S/hyprland.before" "$H/.config/hypr/hyprland.lua" || fail "$1: a refused install.sh changed hyprland.lua"
}

# --- a full install over a legacy one
scenario install none
[[ "$(cat "$S/rc")" == 0 ]] || fail "install.sh failed: $(cat "$S/out")"
LUA="$H/.config/hypr/hyprland.lua"
[[ "$(cat "$LUA")" == "require(\"hypr.autostart\")"$'\n'"-- omarchy-relaunch"$'\n'"pcall(dofile, \"$ANCHOR_LUA\")" ]] \
  || fail "hyprland.lua must carry exactly the anchor line: $(cat "$LUA")"
[[ "$(grep -cF "pcall(dofile, \"$ANCHOR_LUA\")" "$LUA")" == 1 ]] || fail "the anchor line must be present once"
grep -q 'relaunch.lua\|dofile(_rl)' "$LUA" && fail "the legacy bootstrap survived install.sh"
[[ ! -e "$H/.config/omarchy-relaunch/relaunch.lua" ]] || fail "install.sh must remove the legacy loader"
RULES="$H/.config/omarchy-relaunch/rules.lua"
[[ -f "$RULES" && ! -L "$RULES" ]] || fail "rules.lua must be a regular file"
grep -q 'Inspection copy only' "$RULES" || fail "rules.lua must be the inspection copy: $(cat "$RULES")"
grep -qE 'o\.|dofile|require' "$RULES" && fail "the inspection copy must hold no Lua: $(cat "$RULES")"
[[ "$(stat -c '%a' "$H/.config/omarchy-relaunch")" == 700 ]] || fail "the config dir must be 0700"
cmp -s "$ROOT/relaunch" "$H/.local/bin/relaunch" || fail "the relaunch shim must be on PATH"
PLUGIN="$H/.config/omarchy/plugins/io.github.laytonf.relaunch"
for f in manifest.json BarWidget.qml Panel.qml Overlay.qml TxnLifecycle.js CoreInstall.js LastBoot.js relaunch \
  packaging/boot-tools.sh packaging/boot-tools.pin packaging/arch/PKGBUILD packaging/arch/omarchy-relaunch.install; do
  cmp -s "$ROOT/$f" "$PLUGIN/$f" || fail "the plugin's $f must be installed"
done
[[ ! -e "$S/pwned" ]] || fail "install.sh ran the user's legacy loader"
grep -qF "$ANCHOR_LUA" "$S/out" || fail "install.sh must report the anchor wiring: $(cat "$S/out")"
extra="$(cat "$S/extra")"
[[ -z "$extra" ]] || fail "install.sh wrote into the system directories: $extra"
[[ "$(cat "$S/core")" == 'lib/omarchy-relaunch/relaunch lib/omarchy-relaunch/relaunch-anchor lib/omarchy-relaunch/relaunchctl share/omarchy-relaunch/anchor.lua ' ]] \
  || fail "install.sh wrote into the core directories: $(cat "$S/core")"
printf '    install: anchor line once, no relaunch.lua, rules.lua an inspection copy, shim + plugin installed\n'

# --- refusals: any part of the core missing or not root-trusted
for fault in no-anchor-lua anchor-lua-writable anchor-dir-writable anchor-lua-symlink no-relaunch-anchor lib-dir-writable; do
  scenario "$fault" "$fault"
  [[ "$(cat "$S/rc")" != 0 ]] || fail "$fault: install.sh must refuse"
  grep -q 'Install the omarchy-relaunch system package first' "$S/out" || fail "$fault: install.sh must say why: $(cat "$S/out")"
  unchanged "$fault"
  printf '    refused, HOME unchanged: %s\n' "$fault"
done

# --- the shim without its engine removes this user's part, and only then. A
# copy with both system paths replaced: the real ones may be installed here.
SH="$(mktemp -d "$WORKDIR/shim.XXXXXX")"
HOOK='pcall(dofile, "/usr/share/omarchy-relaunch/anchor.lua")'
shim_home() { # shim_home <hyprland.lua before wiring>: a wired HOME
  isolated_rm "$SH/h"
  mkdir -p "$SH/h/.config/hypr" "$SH/h/dots" "$SH/h/.config/omarchy-relaunch/launchers" \
    "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch" "$SH/h/.local/bin"
  printf '%b' "$1" >"$SH/before"
  if [[ -n "$(tail -c 1 "$SH/before")" ]]; then
    { cat "$SH/before"; printf '\n%s\n%s' '-- omarchy-relaunch' "$HOOK"; } >"$SH/h/dots/h.lua"
  else
    { cat "$SH/before"; printf '%s\n%s\n' '-- omarchy-relaunch' "$HOOK"; } >"$SH/h/dots/h.lua"
  fi
  chmod 640 "$SH/h/dots/h.lua"
  ln -s "$SH/h/dots/h.lua" "$SH/h/.config/hypr/hyprland.lua"
  sed -e "s#^ENGINE=.*#ENGINE=$SH/engine#" -e "s#^STATE=.*#STATE=$SH/state#" "$ROOT/relaunch" >"$SH/h/.local/bin/relaunch"
  chmod +x "$SH/h/.local/bin/relaunch"
}
shim() { env -i DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent HOME="$SH/h" PATH=/usr/bin:/bin "$SH/h/.local/bin/relaunch" "$@"; }
for before in '-- mine\nrequire("x")\n' '-- no final newline' '-- omarchy-relaunch\n-- a lone marker\n' ''; do
  shim_home "$before"
  rc=0; shim list >/dev/null 2>&1 || rc=$?
  [[ "$rc" == 127 && -d "$SH/h/.config/omarchy-relaunch" ]] || fail "only 'uninstall --yes' may remove anything"
  [[ "$(shim uninstall --yes)" == 'Relaunch removed.' ]] || fail "the shim's teardown failed"
  cmp -s "$SH/before" "$SH/h/dots/h.lua" || fail "the shim did not restore hyprland.lua: $(od -c "$SH/h/dots/h.lua" | head -5)"
  [[ -L "$SH/h/.config/hypr/hyprland.lua" && "$(stat -c %a "$SH/h/dots/h.lua")" == 640 ]] || fail "the shim must keep the symlink and the mode"
  left="$(cd "$SH/h" && find . \( -name '*relaunch*' -o -name 'h.lua.*' \))"
  [[ -z "$left" ]] || fail "the shim left: $left"
done
# The key is left: refused before anything is removed, as the engine does.
shim_home '-- mine\n'; mkdir -p "$SH/state/$UID"; cp "$SH/h/dots/h.lua" "$SH/wired"
if shim uninstall --yes >/dev/null 2>"$SH/err"; then fail "the shim must not report success with the key left"; fi
grep -q "sudo rm -rf $SH/state/$UID" "$SH/err" || fail "the shim must say how to delete the key"
[[ -d "$SH/h/.config/omarchy-relaunch" ]] || fail "a refused teardown must remove nothing"
cmp -s "$SH/wired" "$SH/h/dots/h.lua" || fail "a refused teardown must not edit hyprland.lua"
isolated_rm "$SH/state"
# A relative XDG_CONFIG_HOME names nothing.
shim_home '-- mine\n'; mkdir -p "$SH/cwd/rel/omarchy-relaunch"
(cd "$SH/cwd" && env -i DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent HOME="$SH/h" XDG_CONFIG_HOME=rel PATH=/usr/bin:/bin "$SH/h/.local/bin/relaunch" uninstall --yes) >/dev/null
[[ -d "$SH/cwd/rel/omarchy-relaunch" && ! -e "$SH/h/.config/omarchy-relaunch" ]] || fail "the shim followed a relative XDG_CONFIG_HOME"
# An unmarked legacy line goes; a user's line that only resembles one stays.
shim_home '-- mine\n'
printf '%s\n' '-- omarchy-relaunch' 'dofile("/x/omarchy-relaunch/relaunch.lua") -- mine' >"$SH/before"
{ cat "$SH/before"; grep "^  'local _rl" "$ROOT/relaunch" | sed "s/^  '//; s/'\$//"; } >"$SH/h/dots/h.lua"
shim uninstall --yes >/dev/null
cmp -s "$SH/before" "$SH/h/dots/h.lua" || fail "the shim must remove exactly Relaunch's lines: $(cat "$SH/h/dots/h.lua")"
# A marketplace install once the package is gone: the plugin's copy is the
# only one, and nothing named relaunch is on PATH.
marketplace() {
  shim_home '-- mine\n'
  mv "$SH/h/.local/bin/relaunch" "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch"
}
plugin_shim() { env -i DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent HOME="$SH/h" PATH=/usr/bin:/bin "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch/relaunch" "$@"; }
gone_within() { # gone_within <path> <seconds>
  local i
  for ((i = 0; i < $2 * 10; i++)); do [[ -e "$1" ]] || return 0; sleep 0.1; done
  return 1
}
# The panel's removal: one JSON reply, and the plugin folder goes after it.
marketplace
out="$(plugin_shim uninstall --yes --json)" || fail "the panel's uninstall without the engine failed: $out"
[[ "$out" == '{"ok":true,"uninstalled":true}' ]] || fail "the panel's uninstall must answer as the engine does: $out"
# The panel is drawn from the plugin folder: it is still there when the reply
# has ended, so the panel reads the reply first.
[[ -d "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch" ]] || fail "the plugin folder went before the panel had the reply"
[[ ! -e "$SH/h/.config/omarchy-relaunch" ]] || fail "the panel's uninstall left the config"
cmp -s "$SH/before" "$SH/h/dots/h.lua" || fail "the panel's uninstall did not restore hyprland.lua"
gone_within "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch" 30 || fail "the plugin folder was not removed after the reply"
marketplace; mkdir -p "$SH/state/$UID"
rc=0; out="$(plugin_shim uninstall --yes --json 2>/dev/null)" || rc=$?
[[ "$rc" == 1 ]] || fail "a refused JSON uninstall must exit 1, not $rc"
python3 -I -c 'import json,sys; r=json.loads(sys.argv[1]); assert r["ok"] is False and "sudo rm -rf" in r["error"], r' "$out" \
  || fail "a refused JSON uninstall must be one JSON error saying how to delete the key: $out"
[[ -d "$SH/h/.config/omarchy-relaunch" && -d "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch" ]] || fail "a refused JSON uninstall must remove nothing"
isolated_rm "$SH/state"
# The command the package prints on removal, and the README gives, run as
# written on a PATH without relaunch.
cmd="$(grep -A1 'remove the rest of it with:' "$ROOT/packaging/arch/omarchy-relaunch.install" | tail -1 | sed 's/^ *//')"
grep -qxF "$cmd" "$ROOT/README.md" || fail "README must give the same removal command as the package: $cmd"
mkdir -p "$SH/path"
for f in /usr/bin/*; do
  case "${f##*/}" in relaunch*) ;; *) ln -s "$f" "$SH/path/${f##*/}" ;; esac
done
marketplace
out="$(env -i DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent HOME="$SH/h" PATH="$SH/path" bash -c "$cmd")" || fail "the printed removal command failed: $cmd"
[[ "$out" == 'Relaunch removed.' && ! -e "$SH/h/.config/omarchy-relaunch" && ! -e "$SH/h/.config/omarchy/plugins/io.github.laytonf.relaunch" ]] \
  || fail "the printed removal command did not remove Relaunch: $out"
shim_home '-- mine\n'; printf '#!/bin/sh\necho "engine $*"\n' >"$SH/engine"; chmod +x "$SH/engine"
[[ "$(shim uninstall --yes)" == 'engine uninstall --yes' && -d "$SH/h/.config/omarchy-relaunch" ]] || fail "an installed engine must do the uninstall"
isolated_rm "$SH"
printf '    shim: without the engine, uninstall (and the panel'"'"'s, and the printed command) restores hyprland.lua and removes the files of this user\n'

printf 'ok %s\n' "$(basename "$0")"
