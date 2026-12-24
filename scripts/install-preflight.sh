#!/usr/bin/env bash
# Download and verify the exact preflight release pinned in bin/gate.
# The version and SHA-256 come from bin/gate itself, so there is one pin to review, and the
# download is refused unless the configured release URL answers HTTP 200 with that SHA-256.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
die() { printf 'install-preflight: %s\n' "$1" >&2; exit 1; }

ver="$(sed -nE 's/^readonly PREFLIGHT_VERSION="([^"]+)"$/\1/p' "$ROOT/bin/gate")"
sha="$(sed -nE 's/^readonly PREFLIGHT_SHA256="([^"]+)"$/\1/p' "$ROOT/bin/gate")"
[[ -n "$ver" ]] || die "could not read PREFLIGHT_VERSION from bin/gate"
[[ "$sha" =~ ^[0-9a-fA-F]{64}$ ]] || die "invalid PREFLIGHT_SHA256 in bin/gate"

real_home="$(getent passwd "$(id -u)" | cut -d: -f6 || true)"
real_home="${real_home:-$HOME}"
[[ -n "$real_home" && "$real_home" == /* ]] || die "cannot determine real home"

dest="${PREFLIGHT_INSTALL_DEST:-$real_home/.local/share/preflight/v${ver}/preflight}"
if [[ -x "$dest" ]] && printf '%s  %s\n' "$sha" "$dest" | sha256sum -c --quiet - 2>/dev/null; then
  printf 'install-preflight: v%s already verified at %s\n' "$ver" "$dest"
  exit 0
fi

server="${PREFLIGHT_SERVER_URL:-${GITHUB_SERVER_URL:-}}"
[[ -n "$server" ]] || die "PREFLIGHT_SERVER_URL (or GITHUB_SERVER_URL) must be set to the server hosting preflight releases"
repo="${PREFLIGHT_REPO:-}"
[[ -n "$repo" ]] || die "PREFLIGHT_REPO must be set to the owner/repo hosting preflight releases"

server="${server%/}"
repo="${repo#/}"
repo="${repo%/}"
url="${server}/${repo}/releases/download/v${ver}/preflight-v${ver}-linux-x86_64"

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT

# Refuse redirects (no -L, --max-redirs 0, and require HTTP 200); verify SHA-256 before installing.
http_code="$(curl -sS --max-redirs 0 -w '%{http_code}' "$url" -o "$tmp")" || die "download failed from $url"
[[ "$http_code" == "200" ]] || die "download failed from $url (expected HTTP 200, got HTTP $http_code)"
if ! printf '%s  %s\n' "$sha" "$tmp" | sha256sum -c --quiet - 2>/dev/null; then
  die "sha256 mismatch for download from $url (expected $sha)"
fi

install -Dm0755 "$tmp" "$dest"
actual="$("$dest" --version 2>/dev/null || true)"
[[ "$actual" == "preflight ${ver}" ]] || die "version mismatch after install (got '$actual')"
printf 'install-preflight: installed and verified v%s at %s\n' "$ver" "$dest"
