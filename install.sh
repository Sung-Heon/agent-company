#!/bin/sh
set -eu
store=${AC_STORE:-"$HOME/.local/share/agent-company"}
test -f "$store/journal.sqlite3"
mkdir -p "$store/runtime"
# Hold the same lock file across upgrades, before replacing the pending marker.
if [ -z "${AC_UPGRADE_LOCKED:-}" ]; then
  case "$(/usr/bin/uname -s)" in
    Darwin) set -- /usr/bin/lockf -ks -t 0 ;;
    *) set -- flock -n -o -E 75 ;;
  esac
  status=0
  AC_UPGRADE_LOCKED=1 "$@" "$store/runtime/upgrade.lock" /bin/sh "$0" || status=$?
  if [ "$status" -eq 75 ]; then
    echo "Another upgrade is running; wait for it to finish before retrying" >&2
  fi
  exit "$status"
fi
pending="$store/runtime/upgrade-pending"
rev=$(git rev-parse HEAD)
date -u "+%Y-%m-%dT%H:%M:%SZ $rev" > "$pending.new"
mv "$pending.new" "$pending"
export AC_INSTALL_REVISION="$rev"
exec cargo xtask upgrade
