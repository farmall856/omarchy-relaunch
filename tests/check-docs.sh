#!/usr/bin/env bash
# AGENTS.md stays short and points to the rest: it is at most 150 lines, it
# names every file in docs/design, and every docs/….md path that it, CLAUDE.md
# or a topic file names exists.
#
#   tests/check-docs.sh [ROOT]
set -euo pipefail
ROOT="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
cd "$ROOT"
fail() { printf 'FAIL: %s\n' "$1" >&2; exit 1; }
lines="$(wc -l <AGENTS.md)"
(( lines <= 150 )) || fail "AGENTS.md is $lines lines (at most 150): move detail into docs/"
for f in docs/design/*.md docs/decisions.md docs/contributing.md; do
  [[ -f "$f" ]] || fail "$f is missing"
  grep -qF "\`$f\`" AGENTS.md || fail "AGENTS.md does not name $f"
done
for f in AGENTS.md CLAUDE.md docs/design/*.md docs/decisions.md docs/contributing.md; do
  while IFS= read -r path; do
    [[ -f "$path" ]] || fail "$f names $path, which does not exist"
  done < <(grep -oE 'docs/[A-Za-z0-9_./-]+\.md' "$f" | sort -u)
done
printf 'ok %s (AGENTS.md: %d lines)\n' "$(basename "$0")" "$lines"
