# shellcheck shell=bash
# Sourced by the gate and every harness before it touches the filesystem.
#
#   isolate <root>     HOME, the four XDG_*_HOME variables and TMPDIR move under <root>,
#                      a fresh directory; the run stops if any still resolves
#                      outside it, or if <root> holds the real home.
#   isolated_rm <p>... rm -rf, refused for any path not strictly inside <root>.
#   isolate_cleanup    removes <root> itself (on EXIT).
#
# The real data and config dirs stay readable, for the live checks only, as
# ISOLATE_REAL_DATA_DIRS and ISOLATE_REAL_AUTOSTART.

isolate_die() { printf 'isolate: %s\n' "$1" >&2; exit 97; }

ISOLATE_REAL_HOME="$(getent passwd "$(id -u)" | cut -d: -f6)"
[[ -n "$ISOLATE_REAL_HOME" && "$ISOLATE_REAL_HOME" == /* ]] || isolate_die "cannot find this user's home"
ISOLATE_REAL_HOME="$(realpath -m -- "$ISOLATE_REAL_HOME")"

isolate_inside() { # isolate_inside <path> <dir>: <path> resolves strictly inside <dir>
  local p
  p="$(realpath -m -- "$1")"
  [[ "$p" == "$2"/* ]]
}

isolate() {
  local root="${1:?isolate needs a root}"
  [[ -d "$root" && ! -L "$root" ]] || isolate_die "$root is not a directory"
  root="$(realpath -e -- "$root")"
  if [[ "$root" == / || "$ISOLATE_REAL_HOME/" == "$root"/* ]]; then isolate_die "$root holds the real home"; fi
  if [[ -z "${ISOLATE_REAL_DATA_DIRS:-}" ]]; then
    export ISOLATE_REAL_DATA_DIRS="$ISOLATE_REAL_HOME/.local/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
    export ISOLATE_REAL_AUTOSTART="$ISOLATE_REAL_HOME/.config/hypr/autostart.lua"
  fi
  # The toolchain stays where it is installed.
  [[ -z "${CARGO_HOME:-}" && -d "$ISOLATE_REAL_HOME/.cargo" ]] && export CARGO_HOME="$ISOLATE_REAL_HOME/.cargo"
  [[ -z "${RUSTUP_HOME:-}" && -d "$ISOLATE_REAL_HOME/.rustup" ]] && export RUSTUP_HOME="$ISOLATE_REAL_HOME/.rustup"
  # Nothing under test reaches the live desktop: the system bus (relaunchd,
  # polkit) and Hyprland's socket point at nothing, so a mutated or mistaken
  # path that names an installed program still fails. The live checks that
  # read this desktop's windows on purpose name the real Hyprland themselves.
  if [[ -z "${ISOLATE_DEAD_ENDPOINTS:-}" ]]; then
    export ISOLATE_REAL_HYPRLAND="${HYPRLAND_INSTANCE_SIGNATURE:-}" ISOLATE_DEAD_ENDPOINTS=1
  fi
  export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus
  # A live check (ISOLATE_LIVE_HYPRLAND=1, set by the gate's live() alone)
  # reads this desktop's windows on purpose; everything else gets nothing.
  if [[ "${ISOLATE_LIVE_HYPRLAND:-}" == 1 && -n "${ISOLATE_REAL_HYPRLAND:-}" ]]; then
    export HYPRLAND_INSTANCE_SIGNATURE="$ISOLATE_REAL_HYPRLAND"
  else
    export HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent
  fi
  export ISOLATE_ROOT="$root"
  export HOME="$root/home" XDG_CONFIG_HOME="$root/home/.config" XDG_DATA_HOME="$root/home/.local/share" \
    XDG_STATE_HOME="$root/home/.local/state" XDG_CACHE_HOME="$root/home/.cache"
  isolate_check
  mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_STATE_HOME" "$XDG_CACHE_HOME" "$root/tmp"
  # What a step leaves in a temp file goes with the root.
  export TMPDIR="$root/tmp"
}

isolate_check() { # every variable resolves inside ISOLATE_ROOT
  local v
  [[ -n "${ISOLATE_ROOT:-}" ]] || isolate_die "not isolated"
  for v in HOME XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME; do
    [[ -n "${!v:-}" ]] || isolate_die "$v is unset"
    isolate_inside "${!v}" "$ISOLATE_ROOT" || isolate_die "$v=${!v} is outside $ISOLATE_ROOT"
  done
}

isolate_rm_target() { # what rm -rf <path> deletes: a final symlink itself, not its target
  local p="$1"
  if [[ "$p" == */ || "$p" == */. || "$p" == */.. || "$p" == . || "$p" == .. ]]; then
    realpath -m -- "$p"
  else
    printf '%s/%s\n' "$(realpath -m -- "$(dirname -- "$p")")" "$(basename -- "$p")"
  fi
}

isolated_rm() {
  local p
  [[ -n "${ISOLATE_ROOT:-}" ]] || isolate_die "isolated_rm before isolate"
  for p in "$@"; do
    [[ "$(isolate_rm_target "$p")" == "$ISOLATE_ROOT"/* ]] || isolate_die "refusing to delete $p: outside $ISOLATE_ROOT"
  done
  rm -rf -- "$@"
}

isolate_cleanup() {
  [[ -n "${ISOLATE_ROOT:-}" && -d "$ISOLATE_ROOT" ]] || return 0
  [[ "$ISOLATE_ROOT" != / && "$ISOLATE_REAL_HOME/" != "$ISOLATE_ROOT"/* ]] || isolate_die "refusing to delete $ISOLATE_ROOT"
  chmod -R u+rwx -- "$ISOLATE_ROOT" 2>/dev/null || true
  rm -rf -- "$ISOLATE_ROOT"
}
