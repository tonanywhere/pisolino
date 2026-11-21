#!/bin/sh
# Usage: scripts/verify.sh [--merge BRANCH [--bump required|none]]
# Runs the full gate on this checkout, or on an isolated merge of BRANCH into HEAD.
set -eu

tools=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
exec python3 -B "$tools/verify_merge.py" "$@"
