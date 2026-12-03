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
	if [ "$shell" = herdr ]; then
		case $(basename "$plugin") in
		pisolino-shell) ;;
		*)
			echo "unsupported shell wrapper: $plugin" >&2
			exit 1
			;;
		esac
		continue
	fi
	case $extension in
	zsh|bash) ;;
	*)
		echo "unsupported shell wrapper: $plugin" >&2
		exit 1
		;;
	esac
	test_file="tests/shells/$shell.$extension"
	if [ ! -f "$test_file" ]; then
		echo "missing shell test: $test_file" >&2
		exit 1
	fi
done
herdr_launcher=shells/herdr/pisolino-shell
herdr_checks=false
if [ -d shells/herdr ]; then
	herdr_checks=true
	for file in "$herdr_launcher" tests/shells/herdr.sh; do
		if [ ! -f "$file" ]; then
			echo "missing Herdr shell file: $file" >&2
			exit 1
		fi
	done
	sh -n "$herdr_launcher"
	[ -x "$herdr_launcher" ] || {
		echo "Herdr launcher is not executable: $herdr_launcher" >&2
		exit 1
	}
	sh -n tests/shells/herdr.sh
else
	if [ -f tests/shells/herdr.sh ]; then
		echo "missing Herdr shell directory: shells/herdr" >&2
		exit 1
	fi
	echo "skipping Herdr shell checks: shells/herdr is absent" >&2
fi
if command -v zsh >/dev/null 2>&1; then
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
if [ "$herdr_checks" = true ]; then
	sh tests/shells/herdr.sh
fi
if [ -f tests/install.sh ]; then
	sh tests/install.sh
fi
python3 tests/pty_harness.py
