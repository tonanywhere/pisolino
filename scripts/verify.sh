#!/bin/sh
# Usage: scripts/verify.sh [--merge BRANCH [--bump required|none]]
# Runs the full gate on this checkout, or on an isolated merge of BRANCH into HEAD.
set -eu

# Locate the invoking checkout even when called from another directory.
tools=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
# Import caches must not dirty the target before its cleanliness check.
exec python3 -B "$tools/verify_merge.py" "$@"
