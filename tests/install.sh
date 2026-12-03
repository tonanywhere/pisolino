#!/bin/sh
set -eu

test_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$test_dir/.." && pwd)
temporary_dir=$(mktemp -d)
trap 'rm -rf "$temporary_dir"' EXIT

fail() {
    echo "pisolino installer test failed: $*" >&2
    exit 1
}

case $(uname -m) in
    x86_64 | amd64) target=x86_64-unknown-linux-musl ;;
    aarch64 | arm64) target=aarch64-unknown-linux-musl ;;
    *) fail "unsupported architecture: $(uname -m)" ;;
esac

release_dir="$temporary_dir/release"
mkdir -p "$release_dir/pisolino"
printf '#!/bin/sh\necho "pisolino@test"\n' > "$release_dir/pisolino/pisolino"
chmod 755 "$release_dir/pisolino/pisolino"
cp "$root/shells/herdr/pisolino-shell" "$release_dir/pisolino/pisolino-shell"
chmod 755 "$release_dir/pisolino/pisolino-shell"
cp "$root/README.md" "$release_dir/pisolino/"
(cd "$release_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$release_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

missing_shell_dir="$temporary_dir/missing-shell"
mkdir -p "$missing_shell_dir/pisolino"
printf '#!/bin/sh\necho "pisolino@test"\n' > "$missing_shell_dir/pisolino/pisolino"
chmod 755 "$missing_shell_dir/pisolino/pisolino"
cp "$root/README.md" "$missing_shell_dir/pisolino/"
(cd "$missing_shell_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$missing_shell_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

missing_binary_dir="$temporary_dir/missing-binary"
mkdir -p "$missing_binary_dir/pisolino"
cp "$root/README.md" "$missing_binary_dir/pisolino/"
(cd "$missing_binary_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$missing_binary_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

mismatch_dir="$temporary_dir/mismatch"
mkdir -p "$mismatch_dir"
cp "$release_dir/pisolino-$target.tar.gz" "$mismatch_dir/"
printf '%s  %s\n' \
    '0000000000000000000000000000000000000000000000000000000000000000' \
    "pisolino-$target.tar.gz" > "$mismatch_dir/SHA256SUMS"

unsupported_dir="$temporary_dir/unsupported"
mkdir -p "$unsupported_dir/pisolino"
printf '#!/bin/sh\nexit 2\n' > "$unsupported_dir/pisolino/pisolino"
chmod 755 "$unsupported_dir/pisolino/pisolino"
printf '#!/bin/sh\n' > "$unsupported_dir/pisolino/pisolino-shell"
chmod 755 "$unsupported_dir/pisolino/pisolino-shell"
cp "$root/README.md" "$unsupported_dir/pisolino/"
(cd "$unsupported_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$unsupported_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

shadow_dir="$temporary_dir/shadow-bin"
mkdir -p "$shadow_dir"
printf '#!/bin/sh\necho "pisolino@shadow"\n' > "$shadow_dir/pisolino"
chmod 755 "$shadow_dir/pisolino"

run_install() {
    home=$1
    bin_dir=$2
    output=$3
    release=$4
    shift 4
    mkdir -p "$home"
    env -u ZSH HOME="$home" \
        PISOLINO_BIN_DIR="$bin_dir" \
        PISOLINO_RELEASE_URL="file://$release" "$@" \
        sh "$root/install.sh" > "$output" 2>&1
}

check_eval_lines() {
    output=$1
    command grep -qF 'eval "$(pisolino init bash)"' "$output" ||
        fail "bash eval line was not printed"
    command grep -qF 'eval "$(pisolino init zsh)"' "$output" ||
        fail "zsh eval line was not printed"
}

check_clean_home() {
    home=$1
    bin_dir=$2
    shift 2
    entries=$(find "$home" -mindepth 1 | sort)
    expected=$(printf '%s\n' \
        "$home/.local" "$home/.local/bin" \
        "$bin_dir/pisolino" "$bin_dir/pisolino-shell" \
        "$@" | sort)
    [ "$entries" = "$expected" ] ||
        fail "installer wrote unexpected entries under HOME: $entries"
}

check_empty_home() {
    home=$1
    entries=$(find "$home" -mindepth 1)
    [ -z "$entries" ] || fail "failed install wrote entries under HOME: $entries"
}

home="$temporary_dir/home-clean"
bin_dir="$home/.local/bin"
output="$temporary_dir/clean-output"
run_install "$home" "$bin_dir" "$output" "$release_dir"

[ -x "$bin_dir/pisolino" ] || fail "binary was not installed"
[ -x "$bin_dir/pisolino-shell" ] || fail "pisolino-shell was not installed"
command cmp -s "$bin_dir/pisolino-shell" "$root/shells/herdr/pisolino-shell" ||
    fail "installed launcher differs from the source"
printf 'exit 0\n' |
    /usr/bin/env -i HOME="$home" PATH="$bin_dir:/usr/bin:/bin" SHELL=/bin/sh \
        "$bin_dir/pisolino-shell" ||
    fail "installed launcher did not start /bin/sh"
check_clean_home "$home" "$bin_dir"
check_eval_lines "$output"

home="$temporary_dir/home-shadow"
bin_dir="$home/.local/bin"
output="$temporary_dir/shadow-output"
run_install "$home" "$bin_dir" "$output" "$release_dir" "PATH=$shadow_dir:$PATH"

[ -x "$bin_dir/pisolino" ] || fail "binary was not installed with a shadowing pisolino"
check_clean_home "$home" "$bin_dir"
command grep -q "resolves to $shadow_dir/pisolino" "$output" ||
    fail "shadowing pisolino warning was not printed"

home="$temporary_dir/home-zsh"
zsh_root="$home/.oh-my-zsh"
mkdir -p "$zsh_root/custom"
bin_dir="$home/.local/bin"
output="$temporary_dir/zsh-output"
run_install "$home" "$bin_dir" "$output" "$release_dir" "ZSH=$zsh_root"

[ -x "$bin_dir/pisolino" ] || fail "binary was not installed with an Oh My Zsh checkout"
[ ! -e "$zsh_root/custom/plugins/pisolino" ] ||
    fail "installer created an Oh My Zsh plugin directory"
check_clean_home "$home" "$bin_dir" "$zsh_root" "$zsh_root/custom"
check_eval_lines "$output"

home="$temporary_dir/home-mismatch"
bin_dir="$home/.local/bin"
output="$temporary_dir/mismatch-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$mismatch_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "mismatched checksum was accepted"
[ ! -e "$bin_dir" ] || fail "mismatched checksum created the binary directory"
check_empty_home "$home"
command grep -q 'checksum mismatch' "$output" ||
    fail "mismatched checksum error was unclear"

home="$temporary_dir/home-missing-binary"
bin_dir="$home/.local/bin"
output="$temporary_dir/missing-binary-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$missing_binary_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "archive without the binary was accepted"
[ ! -e "$bin_dir" ] || fail "archive without the binary created the binary directory"
check_empty_home "$home"
command grep -q 'release archive is missing pisolino$' "$output" ||
    fail "missing binary error was unclear"

home="$temporary_dir/home-missing-shell"
bin_dir="$home/.local/bin"
output="$temporary_dir/missing-shell-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$missing_shell_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "archive without pisolino-shell was accepted"
[ ! -e "$bin_dir" ] || fail "archive without pisolino-shell created the binary directory"
check_empty_home "$home"
command grep -q 'release archive is missing pisolino-shell;' "$output" ||
    fail "missing pisolino-shell error was unclear"

home="$temporary_dir/home-unsupported"
bin_dir="$home/.local/bin"
output="$temporary_dir/unsupported-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$unsupported_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "release without init support was accepted"
[ ! -e "$bin_dir" ] || fail "release without init support created the binary directory"
check_empty_home "$home"
command grep -q "cannot provide 'pisolino init'" "$output" ||
    fail "unsupported release error was unclear"

echo "pisolino installer tests passed"
