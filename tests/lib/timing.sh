# shellcheck shell=bash
# Step headers that also time each step. With GATE_TIMINGS naming a file, each
# step's wall time (microseconds) and name are appended to it as one line, so
# bin/gate can print one table for itself and tests/gate.sh.
_step_name="" _step_start=0
step_end() {
  if [[ -n "$_step_name" && -n "${GATE_TIMINGS:-}" ]]; then
    printf '%s\t%s\n' "$(( ${EPOCHREALTIME/./} - _step_start ))" "$_step_name" >>"$GATE_TIMINGS"
  fi
  _step_name=""
}
step() {
  step_end
  _step_name="$1" _step_start="${EPOCHREALTIME/./}"
  printf '\n==> %s\n' "$1"
}
# The table: each step's seconds and share of the total, slowest first.
timings_table() {
  [[ -s "${GATE_TIMINGS:-}" ]] || return 0
  awk -F'\t' '{ t[NR]=$1; n[NR]=$2; s+=$1 } END {
    printf "\n%8s %6s  %s\n", "seconds", "share", "step"
    for (i = 1; i <= NR; i++) printf "%8.1f %5.1f%%  %s\n", t[i]/1e6, 100*t[i]/s, n[i]
    printf "%8.1f %5.1f%%  %s\n", s/1e6, 100, "total"
  }' "$GATE_TIMINGS" | { IFS= read -r h; printf '%s\n' "$h"; IFS= read -r h; printf '%s\n' "$h"; sort -rn; }
}
