#!/bin/sh
# Install pisolino from a GitHub release.
#   curl -fsSL https://github.com/ton-anywhere/pisolino/releases/latest/download/install.sh | sh
# Environment:
#   PISOLINO_VERSION   release tag to install, such as v0.4.2 (default: latest)
#   PISOLINO_BIN_DIR   binary destination (default: ~/.local/bin)
#   ZSH_CUSTOM         Oh My Zsh custom directory (default: $ZSH/custom)
set -eu

repo="ton-anywhere/pisolino"

fail() {
    echo "pisolino install: $*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1 || fail "missing required command: $1"
}

[ "$(uname -s)" = Linux ] || fail "only Linux is supported"
for command in curl tar sha256sum zsh; do
    need "$command"
done

case "$(uname -m)" in
    x86_64 | amd64) target=x86_64-unknown-linux-musl ;;
    aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
    *) fail "no release build for $(uname -m); build from source (see docs/install.md)" ;;
esac

oh_my_zsh="${ZSH:-$HOME/.oh-my-zsh}"
[ -d "$oh_my_zsh" ] || fail "Oh My Zsh not found at $oh_my_zsh; set ZSH to its checkout"
plugin_dir="${ZSH_CUSTOM:-$oh_my_zsh/custom}/plugins/pisolino"
bin_dir="${PISOLINO_BIN_DIR:-$HOME/.local/bin}"

if [ -n "${PISOLINO_VERSION:-}" ]; then
    base_url="https://github.com/$repo/releases/download/$PISOLINO_VERSION"
else
    base_url="https://github.com/$repo/releases/latest/download"
fi
archive="pisolino-$target.tar.gz"

work_dir=$(mktemp -d)
trap 'rm -rf "$work_dir"' EXIT INT TERM

echo "Downloading $archive"
curl -fsSL -o "$work_dir/$archive" "$base_url/$archive"
curl -fsSL -o "$work_dir/SHA256SUMS" "$base_url/SHA256SUMS"
(cd "$work_dir" && grep " $archive\$" SHA256SUMS | sha256sum -c --quiet -) ||
    fail "checksum mismatch for $archive"
tar -xzf "$work_dir/$archive" -C "$work_dir"

if [ -L "$plugin_dir" ]; then
    rm "$plugin_dir"
fi
mkdir -p "$bin_dir" "$plugin_dir"
install -m 755 "$work_dir/pisolino/pisolino" "$bin_dir/pisolino"
install -m 644 "$work_dir/pisolino/pisolino.plugin.zsh" "$plugin_dir/pisolino.plugin.zsh"

echo "Installed $("$bin_dir/pisolino" --version 2>/dev/null || echo pisolino) to $bin_dir"
echo "Installed the plugin to $plugin_dir"

case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo "WARNING: $bin_dir is not on PATH; add it in ~/.zshrc" ;;
esac

if zsh -ic 'print -r -- "$plugins"' 2>/dev/null | grep -qw pisolino; then
    echo "Done. Start a new shell: exec zsh"
else
    echo
    echo "Last step: add pisolino to plugins=(...) in ~/.zshrc, then run: exec zsh"
fi
