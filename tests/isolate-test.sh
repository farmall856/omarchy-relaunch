#!/usr/bin/env bash
# shellcheck disable=SC2016  # each bash -c snippet expands in its own shell
# The isolation guard (tests/lib/isolate.sh), executed. Every destructive step
# here aims at a canary in a temp dir, never at a real path: the proof is that
# the guard stops before the step runs.
set -euo pipefail
unset ISOLATE_ROOT ISOLATE_REAL_DATA_DIRS ISOLATE_REAL_AUTOSTART
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LIB="$ROOT/tests/lib/isolate.sh"
fail() { printf 'FAIL: %s\n' "$1" >&2; exit 1; }
REAL="$(getent passwd "$(id -u)" | cut -d: -f6)"

W="$(mktemp -d)"
trap 'rm -rf -- "$W"' EXIT
mkdir -p "$W/canary/omarchy-relaunch"
: >"$W/canary/omarchy-relaunch/config.json"
canary_intact() { [[ -f "$W/canary/omarchy-relaunch/config.json" ]] || fail "$1: the canary was deleted"; }

refused() { # refused <what> <expected message> <cmd...>: exits 97 with that message
  local what="$1" want="$2" rc=0 err
  shift 2
  err="$("$@" 2>&1 >/dev/null)" || rc=$?
  [[ "$rc" == 97 && "$err" == *"$want"* ]] || fail "$what: want exit 97 and '$want', got $rc: $err"
  canary_intact "$what"
}

# --- an inherited XDG_CONFIG_HOME, the 2026-12-03 case: HOME moved, the XDG
# variable left pointing at the real config. A destructive harness step stops.
mkdir -p "$W/r1/home"
refused "inherited XDG_CONFIG_HOME" "XDG_CONFIG_HOME=$REAL/.config is outside" \
  env ISOLATE_ROOT="$W/r1" HOME="$W/r1/home" XDG_CONFIG_HOME="$REAL/.config" \
  XDG_DATA_HOME="$W/r1/d" XDG_STATE_HOME="$W/r1/s" XDG_CACHE_HOME="$W/r1/c" \
  "$ROOT/tests/differential/world.sh" "$W/canary"

# --- each variable alone, into the real home, is refused
for v in HOME XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME; do
  refused "$v into the real home" "$v=$REAL is outside" \
    env ISOLATE_ROOT="$W/r1" HOME="$W/r1/home" XDG_CONFIG_HOME="$W/r1/x" XDG_DATA_HOME="$W/r1/d" \
    XDG_STATE_HOME="$W/r1/s" XDG_CACHE_HOME="$W/r1/c" "$v=$REAL" \
    bash -c '. "$1"; isolate_check; rm -rf -- "$2"' _ "$LIB" "$W/canary"
done

# --- unset, a symlink out of the root, and a `..` escape are refused
refused "unset XDG_STATE_HOME" "XDG_STATE_HOME is unset" \
  env -u XDG_STATE_HOME ISOLATE_ROOT="$W/r1" HOME="$W/r1/home" XDG_CONFIG_HOME="$W/r1/x" \
  XDG_DATA_HOME="$W/r1/d" XDG_CACHE_HOME="$W/r1/c" \
  bash -c '. "$1"; isolate_check; rm -rf -- "$2"' _ "$LIB" "$W/canary"
ln -s "$REAL/.config" "$W/r1/link"
refused "a symlink to the real config" "XDG_CONFIG_HOME=$W/r1/link is outside" \
  env ISOLATE_ROOT="$W/r1" HOME="$W/r1/home" XDG_CONFIG_HOME="$W/r1/link" XDG_DATA_HOME="$W/r1/d" \
  XDG_STATE_HOME="$W/r1/s" XDG_CACHE_HOME="$W/r1/c" \
  bash -c '. "$1"; isolate_check; rm -rf -- "$2"' _ "$LIB" "$W/canary"
refused "a .. escape" "XDG_CACHE_HOME=$W/r1/../canary is outside" \
  env ISOLATE_ROOT="$W/r1" HOME="$W/r1/home" XDG_CONFIG_HOME="$W/r1/x" XDG_DATA_HOME="$W/r1/d" \
  XDG_STATE_HOME="$W/r1/s" XDG_CACHE_HOME="$W/r1/../canary" \
  bash -c '. "$1"; isolate_check; rm -rf -- "$2"' _ "$LIB" "$W/canary"

# --- a root that holds the real home is refused
refused "/ as the root" "/ holds the real home" bash -c '. "$1"; isolate /' _ "$LIB"

# --- a root whose home is a link out of it is refused, before anything is made
mkdir -p "$W/r5"
ln -s "$W/canary" "$W/r5/home"
refused "a home linked out of the root" "HOME=$W/r5/home is outside" bash -c '. "$1"; isolate "$2"' _ "$LIB" "$W/r5"
[[ ! -e "$W/canary/.config" ]] || fail "isolate made directories before refusing"

# --- isolated_rm deletes only inside the root
mkdir -p "$W/r2"
for target in "$W/canary" "$W/r2/../canary" "$W/r2" "$W/r2/" "$W/r2/link-out/omarchy-relaunch" "$W/r2/link-out/"; do
  [[ -e "$W/r2/link-out" ]] || ln -s "$W/canary" "$W/r2/link-out"
  refused "isolated_rm $target" "refusing to delete" bash -c '. "$1"; isolate "$2"; isolated_rm "$3"' _ "$LIB" "$W/r2" "$target"
done
# a link inside the root is removed itself; its target outside is kept
bash -c '. "$1"; isolate "$2"; isolated_rm "$2/link-out"' _ "$LIB" "$W/r2" || fail "isolated_rm refused a link inside the root"
[[ ! -L "$W/r2/link-out" ]] || fail "isolated_rm kept the link"
canary_intact "isolated_rm of a link out"
refused "isolated_rm before isolate" "isolated_rm before isolate" bash -c '. "$1"; isolated_rm "$2"' _ "$LIB" "$W/canary"

# --- isolate moves all five, overriding whatever was inherited, and the
# shim's own teardown then stays inside the root
mkdir -p "$W/r3"
got="$(env HOME="$REAL" XDG_CONFIG_HOME="$REAL/.config" bash -c \
  '. "$1"; isolate "$2"; printf "%s\n" "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME" "$TMPDIR"' \
  _ "$LIB" "$W/r3")"
r3="$(realpath -e "$W/r3")"
while IFS= read -r p; do [[ "$p" == "$r3"/* ]] || fail "isolate left $p outside $r3"; done <<<"$got"
[[ "$(wc -l <<<"$got")" == 6 ]] || fail "isolate set: $got"

mkdir -p "$W/r4"
sed -e 's|^ENGINE=/usr/lib/omarchy-relaunch/relaunch$|ENGINE=/nonexistent/relaunch-isolate-test|' \
  -e 's|^STATE=/var/lib/omarchy-relaunch$|STATE=/nonexistent/relaunch-isolate-test-state|' \
  "$ROOT/relaunch" >"$W/shim"
chmod +x "$W/shim"
if ! grep -q '^ENGINE=/nonexistent/' "$W/shim" || ! grep -q '^STATE=/nonexistent/' "$W/shim"; then
  fail "the shim copy still names a real path"
fi
env HOME="$W/canary/.." XDG_CONFIG_HOME="$W/canary" bash -c \
  '. "$1"; isolate "$2"; mkdir -p "$XDG_CONFIG_HOME/omarchy-relaunch"; "$3" uninstall --yes >/dev/null
   [[ ! -e "$XDG_CONFIG_HOME/omarchy-relaunch" ]]' _ "$LIB" "$W/r4" "$W/shim" \
  || fail "the shim's teardown did not run in the root"
canary_intact "the shim teardown under isolate"

printf 'isolate: inherited and escaping paths refused; teardown stays in the root\n'
