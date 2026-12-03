#!/bin/sh
# Usage: curl -fsSL https://pisolino.dev/install.sh | sh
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

if [ -z "${HOME:-}" ] && [ -z "${PISOLINO_BIN_DIR:-}" ]; then
    fail "HOME is not set; set HOME or PISOLINO_BIN_DIR"
fi
bin_dir="${PISOLINO_BIN_DIR:-${HOME:-}/.local/bin}"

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
[ -f "$work_dir/pisolino/pisolino-shell" ] ||
    fail "release archive is missing pisolino-shell; this release predates the Herdr launcher, install a newer release"
"$work_dir/pisolino/pisolino" init bash >/dev/null 2>&1 ||
    fail "this release cannot provide 'pisolino init'; install a newer release for this architecture"

mkdir -p "$bin_dir"
install -m 755 "$work_dir/pisolino/pisolino" "$bin_dir/pisolino" ||
    fail "could not install pisolino"
install -m 755 "$work_dir/pisolino/pisolino-shell" "$bin_dir/pisolino-shell" ||
    fail "could not install pisolino-shell; pisolino was replaced"

echo "Installed $("$bin_dir/pisolino" --version 2>/dev/null || echo pisolino) to $bin_dir"

case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) echo "WARNING: $bin_dir is not on PATH; add it in ~/.bashrc or ~/.zshrc" ;;
esac

resolved="$(command -v pisolino 2>/dev/null || true)"
if [ -n "$resolved" ] && [ "$resolved" != "$bin_dir/pisolino" ]; then
    echo "WARNING: pisolino on PATH resolves to $resolved, not $bin_dir/pisolino; the eval lines will run $resolved"
fi

echo
echo "For bash, add this line to ~/.bashrc:"
echo "  eval \"\$(pisolino init bash)\""
echo
echo "For Zsh, add this line to ~/.zshrc:"
echo "  eval \"\$(pisolino init zsh)\""
echo
echo "Then start a new shell."
