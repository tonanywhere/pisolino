#!/bin/sh
# Usage: scripts/verify.sh [--merge BRANCH [--bump required|none]]
set -eu

tools=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec python3 -B "$tools/verify_merge.py" "$@"
