#!/usr/bin/env bash
# AGENTS.md stays short and points to the rest: it is at most 150 lines, keeps
# the rules every task needs, and names every topic file. Every topic file is
# there with content, and every docs/….md path that AGENTS.md, CLAUDE.md or a
# topic file names exists. It cannot tell whether a rule's meaning changed.
#
#   tests/check-docs.sh [ROOT]
set -euo pipefail
ROOT="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
cd "$ROOT"
fail() { printf 'FAIL: %s\n' "$1" >&2; exit 1; }
lines="$(wc -l <AGENTS.md)"
(( lines <= 150 )) || fail "AGENTS.md is $lines lines (at most 150): move detail into docs/"
# The line limit pushes text out of AGENTS.md; these must not go with it.
text="$(tr -s '[:space:]' ' ' <AGENTS.md)"
while IFS= read -r must; do
  [[ "$text" == *"$must"* ]] || fail "AGENTS.md no longer says: $must"
done <<'MUST'
Do not rename the id without updating
## What Relaunch promises
**The one guarantee: clean removal.**
**Stored data must be visible and manageable by the user.**
is not acceptable no matter how useful it would be
window titles are the sensitive case
no background sampling, no timers, no daemon
**No speculative persistence.**
**User control, privacy and predictability beat a more complete restore.**
**Nothing unsigned launches, and only `relaunchd` signs.**
**Relaunch never writes `autostart.lua`.**
**Clean removal is the one guarantee.**
do not reopen it in a review
**Every QML `Text` sets `textFormat: Text.PlainText`**
**Never edit `/usr/share/omarchy/`.**
**Only Claude writes code; other agents review.**
**The user's stated decisions are the authority.**
Never point a test at the installed service or the live key.
**Two release channels.**
MUST
for t in architecture signing capture boot files-and-removal panel; do
  [[ -f "docs/design/$t.md" ]] || fail "docs/design/$t.md is missing"
done
for f in docs/design/*.md docs/decisions.md docs/contributing.md; do
  [[ -f "$f" ]] || fail "$f is missing"
  (( $(wc -l <"$f") >= 15 )) || fail "$f is nearly empty"
  grep -qF "\`$f\`" AGENTS.md || fail "AGENTS.md does not name $f"
done
for f in AGENTS.md CLAUDE.md docs/design/*.md docs/decisions.md docs/contributing.md; do
  while IFS= read -r path; do
    [[ -f "$path" ]] || fail "$f names $path, which does not exist"
  done < <(grep -oE 'docs/[A-Za-z0-9_./-]+\.md' "$f" | sort -u)
done
printf 'ok %s (AGENTS.md: %d lines)\n' "$(basename "$0")" "$lines"
