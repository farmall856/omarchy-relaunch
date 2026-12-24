#!/usr/bin/env bash
# Verify bin/gate's SHA-256 pin, missing/tampered binary refusals, CI --resume
# refusal, and that tests/gate.sh is retired as a direct entry point.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() { printf 'FAIL: gate-shim-test: %s\n' "$1" >&2; exit 1; }

# Locate the pinned preflight binary the same way bin/gate does.
real_home="$(getent passwd "$(id -u)" | cut -d: -f6)"
ver="$(sed -nE 's/^readonly PREFLIGHT_VERSION="([^"]+)"$/\1/p' "$ROOT/bin/gate")"
[[ -n "$ver" ]] || fail "could not read PREFLIGHT_VERSION from bin/gate"
real_bin="${PREFLIGHT_BIN:-$real_home/.local/share/preflight/v${ver}/preflight}"
[[ -x "$real_bin" ]] || fail "pinned preflight binary not found at $real_bin"

# 1. Valid pinned binary passes --version.
out="$(PREFLIGHT_BIN="$real_bin" "$ROOT/bin/gate" --version 2>&1)"
[[ "$out" == "preflight ${ver}" ]] || fail "expected 'preflight ${ver}', got '$out'"

# 2. Missing binary is refused (exit 1).
set +e
out="$(PREFLIGHT_BIN="$TMP/does-not-exist" "$ROOT/bin/gate" --version 2>&1)"
rc=$?
set -e
(( rc == 1 )) || fail "missing binary: expected exit 1, got $rc ($out)"
[[ "$out" == *"missing preflight binary"* ]] || fail "missing binary: unexpected output '$out'"

# 3. Tampered binary (1 byte appended) is refused by SHA-256 pin (exit 1).
cp "$real_bin" "$TMP/preflight-tampered"
printf 'X' >>"$TMP/preflight-tampered"
chmod 0755 "$TMP/preflight-tampered"
set +e
out="$(PREFLIGHT_BIN="$TMP/preflight-tampered" "$ROOT/bin/gate" --version 2>&1)"
rc=$?
set -e
(( rc == 1 )) || fail "tampered binary: expected exit 1, got $rc ($out)"
[[ "$out" == *"sha256 mismatch"* ]] || fail "tampered binary: unexpected output '$out'"

# 4. Wrong executable (/bin/true) is refused by SHA-256 pin (exit 1).
cp /bin/true "$TMP/preflight-fake"
chmod 0755 "$TMP/preflight-fake"
set +e
out="$(PREFLIGHT_BIN="$TMP/preflight-fake" "$ROOT/bin/gate" --version 2>&1)"
rc=$?
set -e
(( rc == 1 )) || fail "fake binary: expected exit 1, got $rc ($out)"
[[ "$out" == *"sha256 mismatch"* ]] || fail "fake binary: unexpected output '$out'"

# 5. CI/runner refuses --resume (exit 2).
set +e
out="$(CI=true GATE_CONTEXT=runner PREFLIGHT_BIN="$real_bin" "$ROOT/bin/gate" --resume 2>&1)"
rc=$?
set -e
(( rc == 2 )) || fail "CI --resume: expected exit 2, got $rc ($out)"
[[ "$out" == *"--resume is refused on CI/runner"* ]] || fail "CI --resume: unexpected output '$out'"

# 6. tests/gate.sh is retired as a direct entry point (exit 2).
set +e
out="$(env -u RELAUNCH_LEGACY_GATE "$ROOT/tests/gate.sh" 2>&1)"
rc=$?
set -e
(( rc == 2 )) || fail "retired tests/gate.sh: expected exit 2, got $rc ($out)"
[[ "$out" == *"retired"* ]] || fail "retired tests/gate.sh: unexpected output '$out'"

# 7. scripts/install-preflight.sh fails clearly when server URL or repo env vars are unset.
set +e
out="$(env -u PREFLIGHT_SERVER_URL -u GITHUB_SERVER_URL -u PREFLIGHT_REPO \
  PREFLIGHT_INSTALL_DEST="$TMP/missing-bin" "$ROOT/scripts/install-preflight.sh" 2>&1)"
rc=$?
set -e
(( rc == 1 )) || fail "install-preflight missing server: expected exit 1, got $rc ($out)"
[[ "$out" == *"PREFLIGHT_SERVER_URL"* ]] || fail "install-preflight missing server: unexpected output '$out'"

set +e
out="$(env -u PREFLIGHT_REPO PREFLIGHT_SERVER_URL="https://example.invalid" \
  PREFLIGHT_INSTALL_DEST="$TMP/missing-bin" "$ROOT/scripts/install-preflight.sh" 2>&1)"
rc=$?
set -e
(( rc == 1 )) || fail "install-preflight missing repo: expected exit 1, got $rc ($out)"
[[ "$out" == *"PREFLIGHT_REPO"* ]] || fail "install-preflight missing repo: unexpected output '$out'"

printf 'ok gate-shim-test (8 checks)\n'
