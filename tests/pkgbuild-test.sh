#!/usr/bin/env bash
# The Arch package (packaging/arch/PKGBUILD), packaged from this tree into a
# scratch directory: it owns files only under /usr. The signing keys under
# /var/lib/omarchy-relaunch, which systemd's StateDirectory= creates and no
# package owns, are deleted by its removal hook and by nothing else: an
# install or upgrade never touches them. The hooks run here with every command
# that could change the system replaced by a recorder.
#
#   tests/pkgbuild-test.sh   (needs the release core in core/target/release)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
W="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/isolate.sh"
isolate "$W"
trap isolate_cleanup EXIT
fail() { printf 'FAIL: %s\n' "$1" >&2; exit 1; }
mkdir -p "$W/src" "$W/pkg"
ln -s "$ROOT" "$W/src/omarchy-relaunch"
(cd "$ROOT" && bash -c 'set -e; source packaging/arch/PKGBUILD; srcdir="$1"; pkgdir="$2"; package' _ "$W/src" "$W/pkg") \
  || fail "package() failed"
mapfile -t files < <(cd "$W/pkg" && find . \( -type f -o -type l \) | sed 's|^\.||' | sort)
(( ${#files[@]} > 0 )) || fail "package() installed nothing"
for f in "${files[@]}"; do
  [[ "$f" == /usr/* ]] || fail "the package owns $f, outside /usr"
done
[[ -x "$W/pkg/usr/lib/omarchy-relaunch/relaunchd" ]] || fail "the package lacks relaunchd"
hook() { # hook <function>: what it would run, or nothing if it has none
  (
    exec 3>&1
    # shellcheck disable=SC2329  # called by the hooks
    cat() { :; }
    # shellcheck disable=SC2329
    rm() { echo "rm $*"; }
    # shellcheck disable=SC2329
    systemctl() { echo "systemctl $*" >&3; }
    trap - EXIT
    unset -f pre_install post_install pre_upgrade post_upgrade pre_remove post_remove
    # shellcheck source=/dev/null
    source "$ROOT/packaging/arch/omarchy-relaunch.install"
    # shellcheck disable=SC2123  # nothing on PATH can run from a hook
    PATH=/nonexistent
    if declare -F "$1" >/dev/null; then "$1"; fi
  )
}
# Nothing in it can step around the recorders.
if grep -nE '/bin/|(^|[^a-z])(command|builtin|exec|eval|env) ' "$ROOT/packaging/arch/omarchy-relaunch.install"; then
  fail "a hook may run only a plain command"
fi
for f in pre_install post_install pre_upgrade post_upgrade pre_remove; do
  [[ -z "$(hook "$f")" ]] || fail "$f runs: $(hook "$f")"
done
[[ "$(hook post_remove)" == "rm -rf /var/lib/omarchy-relaunch" ]] || fail "post_remove runs: $(hook post_remove)"
printf 'ok %s (%d files, all under /usr; only removal deletes the keys)\n' "$(basename "$0")" "${#files[@]}"
