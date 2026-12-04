#!/usr/bin/env bash
# The stubs are scripts: their $ expands when they run, not here.
# shellcheck disable=SC2016
# packaging/boot-tools.sh, black-box, in a sandbox: curl, sudo, pacman, makepkg,
# fakeroot, gh and uname are stand-ins on PATH that record what they were asked
# and install nothing. Each case copies packaging/ fresh and may rewrite its pin.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
W="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/isolate.sh"
isolate "$W"
trap isolate_cleanup EXIT

BIN="$W/bin"
mkdir -p "$BIN"
stub() { printf '#!/usr/bin/env bash\n%s\n' "$2" >"$BIN/$1"; chmod +x "$BIN/$1"; }
# curl -… -o FILE URL: logs the URL and writes the fixture asset to FILE.
stub curl 'out=""; while (($#)); do [[ "$1" == -o ]] && { out="$2"; shift; }; u="$1"; shift; done
printf "curl %s\n" "$u" >>"$LOG"; cp "$ASSET" "$out"'
# sudo: logs the command on one line, then runs it unprivileged, with the
# fixed TMPDIR=/run pointed at a sandbox folder and pacman answering from
# /dev/null (with NOTTY, at a path that does not exist). SWAP stands for another process of the user's acting after the
# check, on the file sudo was handed as stdin: "bytes" rewrites it in place,
# same size; "grow" appends to it in place; "relink" replaces it with a symlink
# to other bytes (stdin still holds the checked file).
stub sudo 'printf "sudo %s\n" "${*//$'"'"'\n'"'"'/ }" >>"$LOG"
args=()
for a in "$@"; do
  [[ "$a" == TMPDIR=/run ]] && a="TMPDIR=$ROOTTMP"
  [[ "$a" == PATH=* ]] && a="PATH=$PATH"
  if [[ -n "${NOTTY:-}" ]]; then a="${a//\/dev\/tty/$ROOTTMP/no-tty}"; else a="${a//\/dev\/tty//dev/null}"; fi
  args+=("$a")
  [[ "$a" == -i ]] && args+=("LOG=$LOG")
done
src="$(readlink "/proc/$$/fd/0")"
case "${SWAP:-}" in
  bytes) head -c "$(stat -c %s "$src")" /dev/zero >"$src" ;;
  grow) printf x >>"$src" ;;
  relink) head -c 64 /dev/urandom >"$src.other"; rm -f "$src"; ln -s "$src.other" "$src" ;;
esac
exec "${args[@]}"'
# pacman -U: logs its arguments and the SHA-256 and folder of what it opened.
stub pacman 'if [[ "$1" == -U ]]; then
  f="${*: -1}"
  printf "pacman %s sha=%s dir=%s\n" "$*" "$(sha256sum "$f" | cut -d" " -f1)" "$(stat -c %a "$(dirname "$f")")" >>"$LOG"
  exit 0
fi
[[ "$1" == -Q && -n "${INSTALLED:-}" ]] && { echo "omarchy-relaunch $INSTALLED"; exit 0; }; exit 1'
# makepkg: logs its arguments, where it puts the package and what is in the
# build folder, then leaves a package for the PKGBUILD's version and the machine.
stub makepkg 'printf "makepkg %s PKGDEST=%s PKGEXT=%s [%s]\n" "$*" "${PKGDEST##*/}" "$PKGEXT" "$(LC_ALL=C ls -A | tr "\n" " ")" >>"$LOG"
v="$(sed -n "s/^pkgver=//p" PKGBUILD)-$(sed -n "s/^pkgrel=//p" PKGBUILD)"
out="$PKGDEST/omarchy-relaunch-$v-$(uname -m).pkg.tar.zst"
case "${BUILD:-}" in
  none) ;;
  linked) cp "$ASSET" "$PKGDEST/.real"; ln -s .real "$out" ;;
  two) cp "$ASSET" "$out"; cp "$ASSET" "$PKGDEST/omarchy-relaunch-$v-any.pkg.tar.zst" ;;
  *) cp "$ASSET" "$out" ;;
esac'
stub fakeroot 'exit 0'
stub uname 'echo "${MACHINE:-x86_64}"'
stub gh 'case "$1 ${2:-}" in
  "auth status") [[ -n "${GH:-}" ]] ;;
  "attestation verify") printf "gh %s\n" "$*" >>"$LOG"; [[ "$GH" == ok ]] ;;
  *) exit 2 ;; esac'
# vercmp is pacman's; the real one is used when present.
command -v vercmp >/dev/null || { echo "boot-tools-test: needs vercmp (pacman)" >&2; exit 1; }

ASSET="$W/asset.pkg.tar.zst"
head -c 4096 /dev/urandom >"$ASSET"
SIZE="$(stat -c %s "$ASSET")"
SUM="$(sha256sum "$ASSET" | cut -d' ' -f1)"
COMMIT="$(sed -n 's/^commit=//p' "$ROOT/packaging/boot-tools.pin")"
VER="$(sed -n 's/^version=//p' "$ROOT/packaging/boot-tools.pin")"
FILE="omarchy-relaunch-$VER-x86_64.pkg.tar.zst"

fail=0
n=0
# t <name> <expect-status> <log-pattern|-> <absent-pattern|-> <pin-lines|-> <args…>
t() {
  local name="$1" want="$2" has="$3" hasnt="$4" pin="$5"
  shift 5
  local c="$W/case$n" status=0
  n=$((n + 1))
  mkdir -p "$c"
  cp -r "$ROOT/packaging" "$c/"
  [[ "$pin" == - ]] || printf '%b' "$pin" >"$c/packaging/boot-tools.pin"
  : >"$c/log"
  mkdir -p "$c/root"
  (cd "$c" && env PATH="$BIN:$PATH" LOG="$c/log" ASSET="$ASSET" XDG_RUNTIME_DIR="$c" \
    INSTALLED="${INSTALLED:-}" MACHINE="${MACHINE:-}" GH="${GH:-}" SWAP="${SWAP:-}" BUILD="${BUILD:-}" NOTTY="${NOTTY:-}" ROOTTMP="$c/root" \
    bash "$c/packaging/boot-tools.sh" "$@" >"$c/out" 2>&1) || status=$?
  local bad=""
  [[ "$status" == "$want" ]] || bad="exit $status, wanted $want"
  [[ "$has" == - ]] || grep -qE -- "$has" "$c/log" "$c/out" || bad+=" missing /$has/"
  [[ "$hasnt" == - ]] || ! grep -qE -- "$hasnt" "$c/log" || bad+=" unwanted /$hasnt/"
  [[ -z "$(ls -A "$c/root")" ]] || bad+=" root copy left behind"
  if [[ -n "$bad" ]]; then
    printf 'FAIL %s:%s\n' "$name" "$bad"
    sed 's/^/    /' "$c/out" "$c/log"
    fail=1
  fi
}
released="version=$VER\ncommit=$COMMIT\nfile=$FILE\nsize=$SIZE\nsha256=$SUM\n"

t "lint: the checked-in pin agrees with the PKGBUILD" 0 "^pin ok" - - lint
t "check: no package installed" 0 "^notpkg" - - check
INSTALLED=1.0.0-1 t "check: an older package is installed" 0 "^newer" - - check
INSTALLED="$VER" t "check: the pinned package is installed" 0 "^current" - - check
INSTALLED=99.0.0-1 t "check: a newer package is never downgraded" 0 "^current" - - check
t "check: a broken pin is badpin" 0 "^badpin" - 'version=x\n' check

MACHINE=x86_64 t "x86_64: the pinned release, checked, installed with --needed" 0 \
  "^pacman -U --needed /.*/$FILE sha=$SUM dir=700$" makepkg "$released" install
t "one sudo, with a fixed environment, and the pinned size and SHA-256" 0 \
  "^sudo /usr/bin/env -i PATH=/usr/local/sbin:/usr/local/bin:/usr/bin TMPDIR=/run (LANG=[^ ]+ )?(LC_ALL=[^ ]+ )?(TERM=[^ ]+ )?/usr/bin/bash -c .* boot-tools-root $FILE $SIZE $SUM --needed$" \
  - "$released" install
t "root never opens the user's path; pacman answers on the terminal" 0 \
  'pacman -U "\$@" "\$pkg" </dev/tty boot-tools-root' "boot-tools-root /" "$released" install
t "pacman opens root's copy, not the downloaded file" 0 "^pacman -U --needed .*/root/relaunch-boot-tools\.[^/]+/$FILE " \
  - "$released" install
SWAP=bytes t "a package replaced after the check installs nothing" 1 "changed after it was checked" "^pacman -U" "$released" install
SWAP=grow t "a package grown after the check installs nothing" 1 "changed after it was checked" "^pacman -U" "$released" install
NOTTY=1 t "with no terminal for pacman, it says so and installs nothing" 1 "pacman needs a terminal" "^pacman -U" "$released" install
SWAP=relink t "a path relinked after the check still installs the checked bytes" 0 "^pacman -U .* sha=$SUM " - "$released" install
t "the download is this repo's release for the pinned tag" 0 \
  "^curl https://github.com/farmall856/omarchy-relaunch/releases/download/v${VER%-*}/$FILE$" - "$released" update
t "reinstall reinstalls (no --needed)" 0 "^pacman -U /" "--needed" "$released" reinstall
t "a SHA-256 that is not the pin installs nothing" 1 "SHA-256 is not the pinned one" "^sudo" \
  "version=$VER\ncommit=$COMMIT\nfile=$FILE\nsize=$SIZE\nsha256=${SUM//?/0}\n" install
t "a size that is not the pin installs nothing" 1 "size is not the pinned one" "^sudo" \
  "version=$VER\ncommit=$COMMIT\nfile=$FILE\nsize=$((SIZE + 1))\nsha256=$SUM\n" install
GH=ok t "signed-in gh: the attestation must name the workflow and the pinned commit" 0 \
  "^gh attestation verify .* --repo farmall856/omarchy-relaunch --signer-workflow farmall856/omarchy-relaunch/.github/workflows/release.yml --source-digest $COMMIT --deny-self-hosted-runners" \
  - "$released" install
GH=ok t "signed-in gh: the install follows the attestation" 0 "^pacman -U" - "$released" install
GH=bad t "an attestation that does not verify installs nothing" 1 "attestation does not verify" "^sudo" "$released" install

MACHINE=aarch64 t "aarch64: built from source, never downloaded" 0 \
  "^makepkg --syncdeps --rmdeps --clean PKGDEST=out PKGEXT=.pkg.tar.zst \[PKGBUILD omarchy-relaunch.install out \]" "^curl" "$released" install
MACHINE=aarch64 t "a source build is installed through root's check, as built" 0 \
  "^pacman -U --needed .*/root/relaunch-boot-tools\.[^/]+/omarchy-relaunch-$VER-aarch64\.pkg\.tar\.zst sha=$SUM " "^curl" "$released" install
t "--source on x86_64 builds from source" 0 "^makepkg " "^curl" "$released" install --source
SWAP=bytes t "a built package replaced before root reads it installs nothing" 1 "changed after it was checked" "^pacman -U" "$released" install --source
BUILD=none t "a build that leaves no package installs nothing" 1 "did not leave one" "^sudo" "$released" install --source
BUILD=linked t "a built package that is a symlink installs nothing" 1 "did not leave one" "^sudo" "$released" install --source
BUILD=two t "a build that leaves two packages installs nothing" 1 "did not leave one" "^sudo" "$released" install --source
t "no release pinned yet: built from source" 0 "^pacman -U --needed .*/root/" "^curl" \
  "version=$VER\ncommit=$COMMIT\nfile=\nsize=\nsha256=\n" install
t "a reinstall from source rebuilds without --needed" 0 "^pacman -U /" "--needed" - reinstall --source
t "a PKGBUILD that builds another commit is refused" 1 "_commit is not the pinned commit" "^makepkg" \
  "version=$VER\ncommit=${COMMIT//?/a}\nfile=\nsize=\nsha256=\n" install
t "a PKGBUILD at another version is refused" 1 "version is not the pinned version" "^makepkg" \
  "version=9.9.9-1\ncommit=$COMMIT\nfile=\nsize=\nsha256=\n" install

for bad in "version=$VER\ncommit=$COMMIT\nfile=\nsize=\nsha256=\nextra=1\n" \
  "version=$VER\nversion=$VER\ncommit=$COMMIT\nfile=\nsize=\nsha256=\n" \
  "version=$VER\ncommit=$COMMIT\nfile=other.pkg.tar.zst\nsize=$SIZE\nsha256=$SUM\n" \
  "version=$VER\ncommit=$COMMIT\nfile=$FILE\nsize=\nsha256=$SUM\n" \
  "version=$VER\ncommit=$COMMIT\nfile=\nsize=\n" \
  "version=$VER\ncommit=$COMMIT\nfile=\nsize=\nsha256=\n junk\n"; do
  t "a malformed pin installs nothing: ${bad//\\n/ }" 1 "pin is invalid" "^curl|^sudo|^makepkg" "$bad" install
done
t "an unknown option is refused" 1 "unknown option" "^curl|^sudo|^makepkg" - install --force
t "no command is refused" 1 "usage" - - ""

# Root's half re-checks the values it is given, whoever calls it: a size is
# never evaluated, so an expression in it runs nothing.
eval "$(sed -n "/^ROOT_STEP='/,/'\$/p" "$ROOT/packaging/boot-tools.sh")"
for bad in "$FILE|a[\$(touch $W/ran)]|$SUM" "$FILE|0|$SUM" "../$FILE|$SIZE|$SUM" "$FILE|$SIZE|${SUM}0" \
  "${FILE/x86_64/x86-64}|$SIZE|$SUM" "${FILE/x86_64/x86_64\/..}|$SIZE|$SUM" "${FILE/x86_64/i686}|$SIZE|$SUM"; do
  n=$((n + 1))
  IFS='|' read -r bn bs bsum <<<"$bad"
  out="$(PATH="$BIN:$PATH" TMPDIR="$W" bash -c "$ROOT_STEP" boot-tools-root "$bn" "$bs" "$bsum" <"$ASSET" 2>&1)" && st=0 || st=$?
  if [[ "$st" != 1 || "$out" != *"pin values are not valid"* || -e "$W/ran" ]]; then
    printf 'FAIL root step refuses %s: exit %s: %s\n' "$bad" "$st" "$out"
    fail=1
  fi
done

((fail == 0)) || exit 1
echo "ok boot-tools-test.sh ($n cases)"
