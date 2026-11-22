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
if [ -f tests/omp_extension_runtime.ts ]; then
	if command -v bun >/dev/null 2>&1; then
		bun run tests/omp_extension_runtime.ts
	else
		echo "bun is required for OMP TypeScript runtime checks" >&2
		exit 1
	fi
fi
if [ -f tests/opencode_plugin_runtime.ts ]; then
	if command -v bun >/dev/null 2>&1; then
		bun run tests/opencode_plugin_runtime.ts
	else
		echo "bun is required for opencode TypeScript runtime checks" >&2
		exit 1
	fi
fi
zsh -n pisolino.plugin.zsh
zsh tests/plugin.zsh
python3 tests/pty_harness.py
