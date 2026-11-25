#!/bin/sh
set -eu

tools=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd -- "$1"

export CARGO_NET_OFFLINE=true

python3 "$tools/check_version.py" --root .
python3 tests/version_check.py
python3 tests/verify_merge.py
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
if [ -f deny.toml ]; then
	if command -v cargo-deny >/dev/null 2>&1; then
		cargo-deny check licenses
	else
		echo "skipping license checks: cargo-deny not installed" >&2
	fi
fi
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
if [ -f tests/pi_extension_runtime.ts ]; then
	if command -v node >/dev/null 2>&1; then
		node tests/pi_extension_runtime.ts
	else
		echo "node is required for pi TypeScript runtime checks" >&2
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
for plugin in shells/*/*; do
	[ -f "$plugin" ] || continue
	shell=$(basename "$(dirname "$plugin")")
	extension=${plugin##*.}
	case $extension in
	zsh|bash) ;;
	*)
		echo "unsupported shell plugin: $plugin" >&2
		exit 1
		;;
	esac
	test_file="tests/shells/$shell.$extension"
	if [ ! -f "$test_file" ]; then
		echo "missing shell test: $test_file" >&2
		exit 1
	fi
done
if command -v zsh >/dev/null 2>&1; then
	zsh -n pisolino.plugin.zsh
	for plugin in shells/*/*.zsh; do
		[ -f "$plugin" ] || continue
		zsh -n "$plugin"
	done
	for test_file in tests/*.zsh tests/shells/*.zsh; do
		[ -f "$test_file" ] || continue
		zsh "$test_file"
	done
else
	echo "skipping zsh checks: zsh not installed" >&2
fi
if command -v bash >/dev/null 2>&1; then
	for plugin in shells/*/*.bash; do
		[ -f "$plugin" ] || continue
		bash -n "$plugin"
	done
	for test_file in tests/*.bash tests/shells/*.bash; do
		[ -f "$test_file" ] || continue
		bash "$test_file"
	done
else
	echo "skipping bash checks: bash not installed" >&2
fi
if [ -f tests/install.sh ]; then
	sh tests/install.sh
fi
python3 tests/pty_harness.py
