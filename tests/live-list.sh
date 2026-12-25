#!/usr/bin/env bash
# LIVE `list --json` on this desktop, bash vs the Rust engine (argument 1), with
# every write target sandboxed as `tests/differential.sh --live` does. Apart
# from `running` rows, the two must agree except for D2 rows (a guess whose
# Rust command, split back into words, is bash's one unquoted lowercase class)
# and DLM's delays (bash's `staggerSeconds`, Rust's `preLaunchMs`/
# `postLaunchMs`). Running rows differ by design (DINV): bash hides a class
# pinned anywhere, Rust partitions the open windows. So the Rust output is
# checked against `hyprctl clients` instead: every live window is exactly once
# a pin's window or a running row.
set -euo pipefail
# Never the installed client: a suite names its own stand-in.
unset RELAUNCH_RELAUNCHCTL
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUST="${1:?usage: live-list.sh <rust engine>}"
S="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$(dirname "${BASH_SOURCE[0]}")/lib/isolate.sh"
isolate "$S"
trap isolate_cleanup EXIT
# Snapshot Hyprland once so bash, Rust, and the verifier compare the exact same
# set of live windows even if a window opens, closes, or moves mid-run.
hyprctl clients -j >"$S/clients.json"
hyprctl monitors -j >"$S/monitors.json"
cat >"$S/hyprctl" <<EOF
#!/usr/bin/env bash
case "\${1:-}" in
  clients) cat "$S/clients.json" ;;
  monitors) cat "$S/monitors.json" ;;
  *) exit 1 ;;
esac
EOF
chmod +x "$S/hyprctl"
run() { # run <tag> <engine>
  local sb="$S/$1"; mkdir -p "$sb/cfg"
  if [[ -f "$ISOLATE_REAL_AUTOSTART" ]]; then cp -- "$ISOLATE_REAL_AUTOSTART" "$sb/autostart.lua"; fi
  env HYPRCTL="$S/hyprctl" RELAUNCH_CONFIG_DIR="$sb/cfg" RELAUNCH_DATA_DIRS="$ISOLATE_REAL_DATA_DIRS" RELAUNCH_AUTOSTART="$sb/autostart.lua" RELAUNCH_HYPRLAND_LUA="$sb/hyprland.lua" \
    RELAUNCH_HYPR_CONF="$sb/hyprland.conf" RELAUNCH_PLUGIN_DIR="$sb/plugin" PREFIX="$sb/prefix" \
    "$2" list --json | sed "s#$sb#<W>#g" >"$S/$1.json"
}
run bash "$ROOT/tests/oracle/relaunch"
run rust "$RUST"
python3 -I - "$S/rust.json" "$S/bash.json" "$S/clients.json" <<'EOF'
import json, shlex, sys
r = json.load(open(sys.argv[1])); b = json.load(open(sys.argv[2]))
assert isinstance(b.pop("staggerSeconds"), int)
assert all(isinstance(r.pop(k), int) for k in ("preLaunchMs", "postLaunchMs"))
# Rust-only (DOOD); a fixtures build reads no relaunchd store, so false.
assert r.pop("outOfDate") is False
assert set(r) == set(b), (set(r) ^ set(b))
other = {k for k in r if k != "rows" and r[k] != b[k]}
assert not other, other
clients = json.load(open(sys.argv[3]))
covered = [a for x in r["rows"] if x["kind"] == "relaunch" for a in x.pop("windows")]
running = [x for x in r["rows"] if x["kind"] == "running"]
assert all(x["state"] in ("addable", "unsupported") for x in running), running
seen = sorted(covered + [x["address"] for x in running])
assert seen == sorted(c["address"] for c in clients), (seen, [c["address"] for c in clients])
r["rows"] = [x for x in r["rows"] if x["kind"] != "running"]
b["rows"] = [y for y in b["rows"] if y["kind"] != "running"]
assert len(r["rows"]) == len(b["rows"]), ([x["id"] for x in r["rows"]], [y["id"] for y in b["rows"]])
d2 = 0
for x, y in zip(r["rows"], b["rows"]):
    if x == y:
        continue
    keys = {k for k in set(x) | set(y) if x.get(k) != y.get(k)}
    assert keys == {"exec"}, (x, y)
    assert x["execSource"] == "guess" and y["exec"] == x["class"].lower(), (x, y)
    assert shlex.split(x["exec"]) == [y["exec"]], (x["exec"], y["exec"])
    d2 += 1
print(f"live list: {len(clients)} windows, {len(covered)} a pin's and {len(running)} not in Relaunch "
      f"({sum(x['state'] == 'addable' for x in running)} addable); {len(r['rows'])} other rows "
      f"identical except {d2} D2 guess rows; {len(r['startup'])} startup items")
EOF
