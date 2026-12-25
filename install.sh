#!/bin/sh
# Compatibility wrapper forwarding to ./setup.sh.
set -eu
REPO_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
exec "${REPO_DIR}/setup.sh" "$@"
