#!/bin/sh
# Install pisolino from a GitHub release.
#   curl -fsSL https://github.com/tonanywhere/pisolino/releases/latest/download/install.sh | sh
# Environment:
#   PISOLINO_VERSION     release tag to install, such as v0.8.0 (default: latest)
#   PISOLINO_BIN_DIR     binary destination (default: ~/.local/bin)
#   PISOLINO_BASH_PLUGIN bash plugin destination (default: ~/.local/share/pisolino/pisolino.bash)
#   ZSH                  Oh My Zsh checkout (default: ~/.oh-my-zsh)
#   ZSH_CUSTOM           Oh My Zsh custom directory (default: <checkout>/custom); used only when the checkout exists
#   PISOLINO_RELEASE_URL release base URL override, for mirrors and tests
set -eu

repo="tonanywhere/pisolino"

fail() {
    echo "pisolino install: $*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "missing required command: $1"
}

[ "$(uname -s)" = Linux ] || fail "only Linux is supported"
for command in curl tar; do
    need "$command"
done
if command -v sha256sum >/dev/null 2>&1; then
    checksum() { sha256sum "$@"; }
elif command -v shasum >/dev/null 2>&1; then
    checksum() { shasum -a 256 "$@"; }
else
    fail "missing required command: sha256sum or shasum"
fi

case "$(uname -m)" in
    x86_64 | amd64) target=x86_64-unknown-linux-musl ;;
    aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
    *) fail "no release build for $(uname -m); build from source (see docs/install.md)" ;;
esac

if [ -z "${HOME:-}" ]; then
    [ -n "${PISOLINO_BIN_DIR:-}" ] && [ -n "${PISOLINO_BASH_PLUGIN:-}" ] ||
        fail "HOME is not set; set HOME or PISOLINO_BIN_DIR and PISOLINO_BASH_PLUGIN"
fi
oh_my_zsh="${ZSH:-${HOME:+$HOME/.oh-my-zsh}}"
if [ -n "$oh_my_zsh" ] && [ -d "$oh_my_zsh" ]; then
    plugin_dir="${ZSH_CUSTOM:-$oh_my_zsh/custom}/plugins/pisolino"
else
    plugin_dir=""
    if [ -n "${ZSH:-}" ]; then
        echo "Skipping Zsh plugin: Oh My Zsh not found at $ZSH" >&2
    fi
fi
bin_dir="${PISOLINO_BIN_DIR:-${HOME:-}/.local/bin}"
bash_plugin="${PISOLINO_BASH_PLUGIN:-${HOME:-}/.local/share/pisolino/pisolino.bash}"
case "$bash_plugin" in
    /*) ;;
    *) bash_plugin="$PWD/$bash_plugin" ;;
esac

if [ -n "${PISOLINO_RELEASE_URL:-}" ]; then
    base_url="${PISOLINO_RELEASE_URL%/}"
elif [ -n "${PISOLINO_VERSION:-}" ]; then
    base_url="https://github.com/$repo/releases/download/$PISOLINO_VERSION"
else
    base_url="https://github.com/$repo/releases/latest/download"
fi
archive="pisolino-$target.tar.gz"

work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT INT TERM

echo "Downloading $archive"
curl -fsSL -o "$work_dir/$archive" "$base_url/$archive" ||
    fail "could not download $archive from $base_url"
curl -fsSL -o "$work_dir/SHA256SUMS" "$base_url/SHA256SUMS" ||
    fail "could not download SHA256SUMS from $base_url; cannot verify $archive"

expected=$(awk -v archive="$archive" '
    {
        name = $2
        sub(/^\*/, "", name)
        if (name == archive) {
            print $1
            exit
        }
    }
' "$work_dir/SHA256SUMS")
[ -n "$expected" ] || fail "SHA256SUMS has no entry for $archive"
actual=$(checksum "$work_dir/$archive") || fail "could not compute the checksum of $archive"
actual=${actual%% *}
expected=$(printf '%s' "$expected" | tr 'A-Z' 'a-z')
actual=$(printf '%s' "$actual" | tr 'A-Z' 'a-z')
[ "$actual" = "$expected" ] ||
    fail "checksum mismatch for $archive: expected $expected, got $actual"
tar -xzf "$work_dir/$archive" -C "$work_dir"

[ -f "$work_dir/pisolino/pisolino" ] || fail "release archive is missing pisolino"
[ -f "$work_dir/pisolino/pisolino.plugin.zsh" ] ||
    fail "release archive is missing pisolino.plugin.zsh"
[ -f "$work_dir/pisolino/shells/bash/pisolino.bash" ] ||
    fail "release archive predates bash support; install a release with bash support"
[ -f "$work_dir/pisolino/shells/zsh/pisolino.plugin.zsh" ] ||
    fail "release archive is missing shells/zsh/pisolino.plugin.zsh"

mkdir -p "$bin_dir" "$(dirname "$bash_plugin")"
install -m 755 "$work_dir/pisolino/pisolino" "$bin_dir/pisolino"
install -m 644 "$work_dir/pisolino/shells/bash/pisolino.bash" "$bash_plugin"

if [ -n "$plugin_dir" ]; then
    if [ -L "$plugin_dir" ]; then
        rm "$plugin_dir"
    fi
    mkdir -p "$plugin_dir/shells/zsh"
    install -m 644 "$work_dir/pisolino/pisolino.plugin.zsh" "$plugin_dir/pisolino.plugin.zsh"
    install -m 644 "$work_dir/pisolino/shells/zsh/pisolino.plugin.zsh" \
        "$plugin_dir/shells/zsh/pisolino.plugin.zsh"
fi

echo "Installed $("$bin_dir/pisolino" --version 2>/dev/null || echo pisolino) to $bin_dir"
echo "Installed the bash plugin to $bash_plugin"

case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo "WARNING: $bin_dir is not on PATH; add it in ~/.bashrc or ~/.zshrc" ;;
esac

echo
echo "For bash, add this line to ~/.bashrc:"
echo "  source \"$bash_plugin\""

if [ -n "$plugin_dir" ]; then
    echo
    echo "For Zsh, add pisolino to plugins=(...) in ~/.zshrc, then run: exec zsh"
fi
