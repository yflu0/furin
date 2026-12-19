#!/bin/sh
# Compatibility entry point for source installations.
set -eu
export CODESIGN_IDENTITY="${CODESIGN_IDENTITY:-${FURIN_SIGN_IDENTITY:--}}"
exec "$(dirname "$0")/../../scripts/build-app.sh" "$@"
