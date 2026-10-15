#!/bin/sh
set -eu

# Keep the check list from the invoking checkout, but run it on the candidate.
tools=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd -- "$1"

# Verification must fail on missing dependencies rather than download them.
export CARGO_NET_OFFLINE=true

python3 "$tools/check_version.py" --root .
python3 tests/version_check.py
python3 tests/verify_merge.py
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
zsh -n pisolino.plugin.zsh
zsh tests/plugin.zsh
python3 tests/pty_harness.py
