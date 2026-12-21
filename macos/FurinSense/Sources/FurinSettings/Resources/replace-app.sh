#!/bin/sh
# The staging directory is private, unique, and on the target volume.
set -eu
trap '' HUP
unset FURIN_UPDATE_FAILED
[ "$#" -eq 4 ] || exit 1
pid=$1
target=$2
new=$3
launcher=$4
stage=${new%/*}
# Only remove a private staging sibling created by the installer.
[ "${stage%/*}" = "${target%/*}" ] && [ ! -L "$stage" ] || exit 1
case ${stage##*/} in .furin-update-*) ;; *) exit 1 ;; esac
case "$target" in /*.app) ;; *) exit 1 ;; esac
[ "$new" = "$stage/Furin.app" ] || exit 1
case "$pid" in ''|*[!0-9]*) exit 1 ;; esac
[ "$pid" -gt 1 ] || exit 1
backup="$stage/previous.app"
remaining=120
while kill -0 "$pid" 2>/dev/null; do
  if [ "$remaining" -eq 0 ]; then /bin/rm -rf "$stage"; exit 1; fi
  /bin/sleep 0.25
  remaining=$((remaining - 1))
done
if ! /bin/mv "$target" "$backup"; then
  /bin/rm -rf "$stage"
  exec "$launcher" -n --env FURIN_UPDATE_FAILED=1 "$target"
fi
if ! /bin/mv "$new" "$target"; then
  # Retain the backup for recovery if the filesystem also rejects rollback.
  /bin/mv "$backup" "$target" || exit 1
  /bin/rm -rf "$stage"
  exec "$launcher" -n --env FURIN_UPDATE_FAILED=1 "$target"
fi
/bin/rm -rf "$stage" || :
exec "$launcher" -n "$target"
