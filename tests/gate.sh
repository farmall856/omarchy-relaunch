#!/usr/bin/env bash
# The full test gate. Every step must pass; the first failure stops the run.
#
#   rustfmt + clippy (-D warnings, all targets; all features, then the release
#   default features)  — rust-lint-policy.md
#   THIRD-PARTY-NOTICES.md lists exactly the direct dependencies
#   cargo test (whole workspace)
#   the property tests (core/proptests: their own workspace and lockfile, so
#   proptest never enters the package build's dependency fetch)
#   the fixture suite against the bash oracle AND the Rust engine (retired
#   sections run against the oracle only, each naming its Rust coverage)
#   the differential: oracle self-check, Rust vs goldens, LIVE bash vs Rust
#   the anchor stays environment-free (source and release binary)
#   the §11 restore check: oracle vs engine by identity + placement (fixture,
#   and LIVE on this desktop, sandboxed)
#   install.sh over the release core, black-box (tests/install-test.sh)
#   the boot tools package owns files only under /usr (tests/pkgbuild-test.sh)
#   the boot tools pin agrees with the PKGBUILD, boot-tools.sh installs only
#   what it pins (tests/boot-tools-test.sh), the release workflow pins every
#   action by commit
#   the polkit rule, executed (authorize and purge: AUTH_SELF or NO)
#   qmllint on the panel QML
#   AGENTS.md is at most 150 lines and the docs it points to exist
#   the live key store (/var/lib/omarchy-relaunch/<uid>) and the live config
#   dir are unchanged by it all
#   every step runs isolated: HOME and the four XDG_*_HOME in a temp root
#   (tests/lib/isolate.sh, executed by tests/isolate-test.sh), and no Rust test
#   reads the process's own XDG dirs
#   lint (shellcheck) STRICT on the shell that ships (the `relaunch` shim,
#   install.sh) and the test tooling; REPORT-ONLY on the bash oracle and the
#   suite.
set -euo pipefail
# No inherited override reaches a step: each suite names its own stand-ins, so
# a stray RELAUNCH_RELAUNCHCTL (or any other) cannot point a test at the
# installed service.
while IFS= read -r v; do unset "$v"; done < <(compgen -e | grep -E '^(RELAUNCH_|HYPRCTL$)')
# Nothing under test reaches the live desktop: the system bus (relaunchd,
# polkit) and Hyprland's socket point at nothing, for every step, mutants
# included. A mutated path that names an installed program still fails here.
export DBUS_SYSTEM_BUS_ADDRESS=unix:path=/nonexistent/relaunch-test-bus
export HYPRLAND_INSTANCE_SIGNATURE=relaunch-test-nonexistent

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORE="$ROOT/core"
export CARGO_BUILD_JOBS=4
# The bash engine, kept as the differential oracle until it is retired.
ORACLE="$ROOT/tests/oracle/relaunch"

# The real config dir, read before isolating, to prove the gate leaves it alone.
LIVE_CONFIG="$(getent passwd "$(id -u)" | cut -d: -f6)/.config/omarchy-relaunch"
live_config() { # every entry's path, type, mode, size and content hash
  if [[ -e "$LIVE_CONFIG" ]]; then
    (cd "$LIVE_CONFIG" && find . -printf '%p %y %m %s\n' | sort && find . -type f -print0 | sort -z | xargs -0r sha256sum)
  else
    printf 'absent\n'
  fi
}
LIVE_CONFIG_BEFORE="$(live_config)"

GATE_ROOT="$(mktemp -d)"
# shellcheck source=tests/lib/isolate.sh
. "$ROOT/tests/lib/isolate.sh"
isolate "$GATE_ROOT"
trap isolate_cleanup EXIT

# Shell that must stay shellcheck-clean.
SHELLCHECK_STRICT=(relaunch bin/gate tests/tla.sh docs/tla/gen-cfgs.sh install.sh git-init.sh tests/gate.sh tests/check-notices.sh tests/check-docs.sh tests/capture-test.sh tests/hooks-test.sh tests/install-test.sh tests/anchor-lua-test.sh tests/live-list.sh tests/differential.sh tests/differential/world.sh tests/restore-parity.sh tests/pkgbuild-test.sh packaging/boot-tools.sh packaging/pin-release.sh tests/boot-tools-test.sh tests/isolate-test.sh tests/lib/isolate.sh tests/mutants-shell.sh)
# Reported, not enforced (see header).
SHELLCHECK_REPORT=(tests/oracle/relaunch tests/relaunch-test.sh)

# Differential cases the Rust engine already implements (M1: install-signed,
# the boot flags in text mode, the shell/key probes; M2: the desktop index;
# M3: identity, trust, resolve, capture, labels; M4: propose; M5: the read side;
# M6: ensure-hooks, uninstall, the boot flags; M8: the suite's resolution
# sections as `suite:` scenarios).
# LIVE cases (this desktop's real XDG dirs and windows) run when hyprctl works.
# Live captures, the live index and the legacy resolver differ from bash by
# design (DLM: the generic resolver and web-app index, no terminal list);
# restore-parity.sh --live checks capture instead.
RUST_LIVE_CASES='^live:lookup:'
RUST_PORTED_CASES='^(install-signed|boot-|ensure-hooks|uninstall|probe-|index-dump|lookup:|capture:|resolve:|trust-|label-|propose$|list|snapshot|reload|last-boot|last-session|suite:)'

step() { printf '\n==> %s\n' "$1"; }

# The live key store must come through the gate untouched: no test may reach
# the installed authority service (an un-stubbed `relaunchctl purge` deletes
# this user's signing key, and the next login launches nothing).
LIVE_STORE="/var/lib/omarchy-relaunch/$(id -u)"
live_store() { # the store's public state and the key file's identity, or "absent"
  if [[ -e "$LIVE_STORE/public.json" ]]; then
    stat -c '%i %s %Y' "$LIVE_STORE/public.json"
    sha256sum <"$LIVE_STORE/public.json"
    # Unreadable (0600 root), but its inode, size and mtime are not.
    stat -c 'signing.key %i %s %Y' "$LIVE_STORE/signing.key" 2>/dev/null || printf 'signing.key absent\n'
  else
    printf 'absent\n'
  fi
}
LIVE_STORE_BEFORE="$(live_store)"

step "the isolation guard"
"$ROOT/tests/isolate-test.sh"
# Unit tests build their Env from sandbox_dirs(), never the process's XDG dirs.
leaks="$(cd "$CORE" && grep -rnE 'paths::base_dirs\(\)|BaseDirectories::new\(\)|Env::from_process\(\)' crates/*/src crates/*/tests proptests/tests \
  | grep -vE '^crates/relaunch-sys/src/paths\.rs:|^crates/relaunch-engine/src/main\.rs:|^crates/relaunch-engine/src/env\.rs:[0-9]+:( *&relaunch_sys::paths::base_dirs\(\),| *pub fn from_process\(\)| *let mut dirs = xdg::BaseDirectories::new\(\);)' || true)"
[[ -z "$leaks" ]] || { printf 'a test reads the process XDG dirs:\n%s\n' "$leaks" >&2; exit 1; }
# A unit test's Env comes from Env::for_test, which names no installed component.
bare="$(cd "$CORE" && grep -rn 'Env::from_vars(|_| None' crates/*/src | grep -v '^crates/relaunch-engine/src/env\.rs:' || true)"
[[ -z "$bare" ]] || { printf 'a test builds an Env that can name installed components; use Env::for_test:\n%s\n' "$bare" >&2; exit 1; }
(cd "$CORE" && cargo test -p relaunchctl --test dead_bus --quiet -- --ignored)

step "cargo fmt --check"
(cd "$CORE" && cargo fmt --all --check)

step "cargo clippy -D warnings"
(cd "$CORE" && cargo clippy --workspace --all-targets --all-features -- -D warnings)
(cd "$CORE" && cargo clippy --workspace --all-targets -- -D warnings)

step "third-party notices"
"$ROOT/tests/check-notices.sh"

step "cargo test (default features, then the engine's fixtures build)"
(cd "$CORE" && cargo test --workspace --quiet -- --test-threads 4)
(cd "$CORE" && cargo test -p relaunch-engine --features fixtures --quiet -- --test-threads 4)

step "property tests"
(cd "$CORE/proptests" && cargo fmt --check && cargo clippy --locked --all-targets --quiet -- -D warnings)
(cd "$CORE/proptests" && cargo test --locked --quiet -- --test-threads 4)

step "fixture suite against the bash oracle (+ TxnLifecycle.js)"
RELAUNCH_ENGINE="$ORACLE" "$ROOT/tests/relaunch-test.sh"

step "fixture suite against the Rust engine"
(cd "$CORE" && cargo build -p relaunch-engine --features fixtures --quiet)
RELAUNCH_ENGINE="$CORE/target/debug/relaunch" "$ROOT/tests/relaunch-test.sh"

step "differential: bash oracle vs its goldens"
# The port gate itself (tests/differential.sh <rust engine>) joins at M1+.
(cd "$CORE" && cargo build -p relaunch-anchor --quiet)
"$ROOT/tests/differential.sh" --oracle "$ORACLE"

step "differential: Rust engine vs goldens (ported commands)"
# Grows each milestone until it covers every case (M8). Listed deltas must
# have reviewed expected outputs, or the gate fails.
(cd "$CORE" && cargo build -p relaunch-engine --features fixtures --quiet)
"$ROOT/tests/differential.sh" --cases="$RUST_PORTED_CASES" "$CORE/target/debug/relaunch"

step "capture / install-signed / propose and boot-wiring suites against the Rust engine"
RELAUNCH_ENGINE="$CORE/target/debug/relaunch" "$ROOT/tests/capture-test.sh"
RELAUNCH_ENGINE="$CORE/target/debug/relaunch" "$ROOT/tests/hooks-test.sh"

step "restores as completely as the oracle (spec §11): identity + placement"
(cd "$CORE" && cargo build -p relaunch-anchor --quiet)
"$ROOT/tests/restore-parity.sh" "$CORE/target/debug/relaunch" "$CORE/target/debug/relaunch-anchor"

step "install.sh, black-box over the release core (user namespace + overlays)"
(cd "$CORE" && cargo build --release --quiet)
"$ROOT/tests/install-test.sh" "$CORE/target/release"

step "the boot tools package owns only /usr (Uninstall keeps the key store)"
"$ROOT/tests/pkgbuild-test.sh"

step "the boot tools pin, and the script that installs only what it pins"
"$ROOT/packaging/boot-tools.sh" lint
"$ROOT/tests/boot-tools-test.sh"
unpinned="$(grep -nE '^[[:space:]]*-?[[:space:]]*uses:' "$ROOT/.github/workflows/release.yml" | { grep -vE 'uses: [^@[:space:]]+@[0-9a-f]{40}( |$)' || true; })"
[[ -z "$unpinned" ]] || { printf 'release.yml: an action not pinned by commit:\n%s\n' "$unpinned" >&2; exit 1; }
grep -qE '^[[:space:]]*container: [^@[:space:]]+@sha256:[0-9a-f]{64}$' "$ROOT/.github/workflows/release.yml" || { echo 'release.yml: the container is not pinned by digest' >&2; exit 1; }
printf '    release.yml: every action pinned by commit, the container by digest\n'

step "the root anchor loader (packaging/lua/anchor.lua), executed"
"$ROOT/tests/anchor-lua-test.sh"

step "the polkit rule (packaging/polkit), executed for both actions"
node --test "$ROOT/tests/polkit-rule.test.js" >/dev/null

step "differential: LIVE, bash vs Rust (ported cases)"
if hyprctl clients -j >/dev/null 2>&1; then
  "$ROOT/tests/differential.sh" --live --cases="$RUST_LIVE_CASES" "$ORACLE" "$CORE/target/debug/relaunch"
  "$ROOT/tests/live-list.sh" "$CORE/target/debug/relaunch"
  "$ROOT/tests/restore-parity.sh" --live "$CORE/target/debug/relaunch" "$CORE/target/debug/relaunch-anchor"
else
  printf '    skipped: no Hyprland session reachable\n'
fi

step "the anchor reads no environment override (D-P3)"
# Its only environment read is PATH (the one an argv's bare program name is
# searched on), and the release binary names no RELAUNCH_ variable or HYPRCTL
# at all: it runs launchers' argv directly, never through a shell.
reads="$(grep -rhoE 'env::var(_os)?\("[A-Z_]+"\)' "$CORE/crates/relaunch-anchor/src" | sort -u | tr '\n' ' ')"
[[ "$reads" == 'env::var("PATH") ' ]] || { printf 'relaunch-anchor reads: %s\n' "$reads" >&2; exit 1; }
(cd "$CORE" && cargo build --release -p relaunch-anchor --quiet)
names="$(strings "$CORE/target/release/relaunch-anchor" | { grep -oE 'RELAUNCH_[A-Z_]+|HYPRCTL' || true; } | sort -u | tr '\n' ' ')"
[[ -z "$names" ]] || { printf 'relaunch-anchor binary names: %s\n' "$names" >&2; exit 1; }
printf '    env reads: %s; RELAUNCH_/HYPRCTL names in the binary: %s\n' "$reads" "$names"

step "qmllint"
qmllint "$ROOT/Panel.qml" "$ROOT/BarWidget.qml" "$ROOT/Overlay.qml"

step "shellcheck (strict)"
(cd "$ROOT" && shellcheck "${SHELLCHECK_STRICT[@]}")

step "shellcheck (report only)"
for f in "${SHELLCHECK_REPORT[@]}"; do
  n="$(cd "$ROOT" && shellcheck -f gcc "$f" 2>/dev/null | wc -l || true)"
  printf '    %-24s %s findings\n' "$f" "$n"
done

step "AGENTS.md is short and its links resolve"
"$ROOT/tests/check-docs.sh"

step "the live config dir is untouched"
[[ "$(live_config)" == "$LIVE_CONFIG_BEFORE" ]] \
  || { printf 'the gate changed %s:\n%s\n' "$LIVE_CONFIG" "$(diff <(printf '%s\n' "$LIVE_CONFIG_BEFORE") <(live_config) | head -20)" >&2; exit 1; }
printf '    %s: %s files\n' "$LIVE_CONFIG" "$(grep -c ' f ' <<<"$LIVE_CONFIG_BEFORE" || true)"

step "the live key store is untouched"
[[ "$(live_store)" == "$LIVE_STORE_BEFORE" ]] \
  || { printf 'the gate changed the key store %s: was\n%s\nnow\n%s\n' "$LIVE_STORE" "$LIVE_STORE_BEFORE" "$(live_store)" >&2; exit 1; }
printf '    public.json %s\n    %s\n' "$(head -n1 <<<"$LIVE_STORE_BEFORE")" "$(tail -n1 <<<"$LIVE_STORE_BEFORE")"

printf '\ngate: ok\n'
