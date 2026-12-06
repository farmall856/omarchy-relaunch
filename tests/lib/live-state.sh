# shellcheck shell=bash
# The live state the gate must leave alone, as text to compare before and after.
# Sourced by tests/gate.sh and bin/gate.

# The real config dir, read before isolating, to prove the gate leaves it alone.
LIVE_CONFIG="$(getent passwd "$(id -u)" | cut -d: -f6)/.config/omarchy-relaunch"
live_config() { # every entry's path, type, mode, size and content hash
  if [[ -e "$LIVE_CONFIG" ]]; then
    (cd "$LIVE_CONFIG" && find . -printf '%p %y %m %s\n' | sort && find . -type f -print0 | sort -z | xargs -0r sha256sum)
  else
    printf 'absent\n'
  fi
}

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
