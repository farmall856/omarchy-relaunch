#!/usr/bin/env bash
# The engine mutants cargo test missed, against the shell suites that drive the
# engine binary (the fixture suite, capture, hooks and the differential).
#   mutants-shell.sh <missed.txt> <changes.diff> <workdir>
# Prints the mutants still missed, one per line, without line and column.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MISSED="$1" CHANGES="$2" WORK="$3"
MUTANTS="${MUTANTS_BIN:?}"
CASES='^(install-signed|boot-|ensure-hooks|uninstall|probe-|index-dump|lookup:|capture:|resolve:|trust-|label-|propose$|list|snapshot|reload|last-boot|last-session|suite:)'

grep '^crates/relaunch-engine/' "$MISSED" >"$WORK/engine-missed.txt" || true
grep -v '^crates/relaunch-engine/' "$MISSED" || true
[[ -s "$WORK/engine-missed.txt" ]] || exit 0

(cd "$ROOT/core" && "$MUTANTS" mutants --in-diff "$CHANGES" --list --diff --json \
  --features relaunch-engine/fixtures) >"$WORK/mutants.json"
mkdir -p "$WORK/patches"
python3 -I - "$WORK/mutants.json" "$WORK/engine-missed.txt" "$WORK/patches" <<'EOF'
import json, pathlib, re, sys
bare = lambda name: re.sub(r"^([^:]+):[0-9]+:[0-9]+: ", r"\1: ", name)
wanted = set(pathlib.Path(sys.argv[2]).read_text().splitlines())
out = pathlib.Path(sys.argv[3])
hits = [m for m in json.load(open(sys.argv[1])) if bare(m["name"]) in wanted]
for i, m in enumerate(hits):
    (out / f"{i:03d}.diff").write_text(m["diff"])
    (out / f"{i:03d}.name").write_text(bare(m["name"]))
EOF

C="$WORK/copy"
mkdir -p "$C"
git -C "$ROOT" ls-files -z | (cd "$ROOT" && xargs -0 cp --parents -t "$C")
(cd "$C/core" && cargo build -q -p relaunch-anchor)
for d in "$WORK"/patches/*.diff; do
  name="$(cat "${d%.diff}.name")"
  (cd "$C/core" && patch -s -p0 <"$d")
  caught=false
  if ! (cd "$C/core" && cargo build -q -p relaunch-engine --features fixtures 2>/dev/null); then
    caught=true
  else
    for t in relaunch-test.sh capture-test.sh hooks-test.sh; do
      if ! RELAUNCH_ENGINE="$C/core/target/debug/relaunch" timeout 900 "$C/tests/$t" >/dev/null 2>&1; then
        caught=true
        break
      fi
    done
    if ! $caught && ! timeout 900 "$C/tests/differential.sh" --cases="$CASES" "$C/core/target/debug/relaunch" >/dev/null 2>&1; then
      caught=true
    fi
  fi
  (cd "$C/core" && patch -s -R -p0 <"$d")
  $caught || printf '%s\n' "$name"
done | sort -u
