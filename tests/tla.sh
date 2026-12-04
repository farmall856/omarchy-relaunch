#!/usr/bin/env bash
# Run every TLC config in docs/tla and compare each verdict with
# docs/tla/expected.txt. A config missing from either side fails.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TLA="$ROOT/docs/tla"
JAR="${TLA2TOOLS:-$(getent passwd "$(id -u)" | cut -d: -f6)/.local/share/tla/tla2tools.jar}"
[[ -f "$JAR" ]] || { printf 'tla: no tla2tools.jar at %s (set TLA2TOOLS)\n' "$JAR" >&2; exit 2; }
command -v java >/dev/null || { printf 'tla: java is not installed\n' >&2; exit 2; }

W="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$ROOT/tests/lib/isolate.sh"
isolate "$W"
trap isolate_cleanup EXIT
cp -- "$TLA"/*.tla "$TLA"/*.cfg "$W/"

declare -A want=()
while read -r cfg verdict; do
  [[ -z "$cfg" || "$cfg" == \#* ]] && continue
  want["$cfg"]="$verdict"
done <"$TLA/expected.txt"

bad=0
declare -A seen=()
for path in "$W"/*_*.cfg; do
  cfg="${path##*/}"
  seen["$cfg"]=1
  spec="${cfg%%_*}"
  out="$W/${cfg%.cfg}.out"
  (cd "$W" && java -XX:+UseParallelGC -XX:ParallelGCThreads=2 -cp "$JAR" tlc2.TLC -workers "${TLC_WORKERS:-2}" -deadlock \
    -config "$cfg" -metadir "$W/meta-${cfg%.cfg}" "$spec.tla" >"$out" 2>&1) || true
  if grep -q 'Model checking completed. No error has been found' "$out"; then
    got=pass
  elif inv="$(grep -oE 'Invariant [A-Za-z_0-9]+ is violated' "$out" | head -1)" && [[ -n "$inv" ]]; then
    got="violates $(cut -d' ' -f2 <<<"$inv")"
  elif grep -q 'Temporal properties were violated' "$out"; then
    got="violates temporal"
  else
    got="error: $(grep -m1 -E '^Error|Exception' "$out" || echo 'no verdict')"
  fi
  states="$(grep -oE '[0-9,]+ distinct states found' "$out" | tail -1 || true)"
  if [[ "${want[$cfg]:-}" == "$got" ]]; then
    printf '    ok   %-64s %s (%s)\n' "$cfg" "$got" "${states:-?}"
  else
    printf '    FAIL %-64s want "%s", got "%s"\n' "$cfg" "${want[$cfg]:-<not in expected.txt>}" "$got" >&2
    bad=1
  fi
done
for cfg in "${!want[@]}"; do
  [[ -n "${seen[$cfg]:-}" ]] || { printf '    FAIL %s is in expected.txt but has no config\n' "$cfg" >&2; bad=1; }
done
exit "$bad"
