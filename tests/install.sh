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
mkdir -p "$release_dir/pisolino/shells/zsh" "$release_dir/pisolino/shells/bash"
printf '#!/bin/sh\necho "pisolino@test"\n' > "$release_dir/pisolino/pisolino"
chmod 755 "$release_dir/pisolino/pisolino"
cp "$root/pisolino.plugin.zsh" "$release_dir/pisolino/"
cp "$root/shells/zsh/pisolino.plugin.zsh" "$release_dir/pisolino/shells/zsh/"
cp "$root/shells/bash/pisolino.bash" "$release_dir/pisolino/shells/bash/"
(cd "$release_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$release_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

legacy_dir="$temporary_dir/legacy"
mkdir -p "$legacy_dir/pisolino"
printf '#!/bin/sh\necho "pisolino@test"\n' > "$legacy_dir/pisolino/pisolino"
chmod 755 "$legacy_dir/pisolino/pisolino"
printf '%s\n' \
    'function codex() { :; }' \
    'function omp() { :; }' \
    'function claude() { :; }' \
    'function pi() { :; }' \
    'function opencode() { :; }' > "$legacy_dir/pisolino/pisolino.plugin.zsh"
(cd "$legacy_dir" && tar -czf "pisolino-$target.tar.gz" pisolino)
(cd "$legacy_dir" && sha256sum "pisolino-$target.tar.gz" > SHA256SUMS)

mismatch_dir="$temporary_dir/mismatch"
mkdir -p "$mismatch_dir"
cp "$release_dir/pisolino-$target.tar.gz" "$mismatch_dir/"
printf '%s  %s\n' \
    '0000000000000000000000000000000000000000000000000000000000000000' \
    "pisolino-$target.tar.gz" > "$mismatch_dir/SHA256SUMS"

run_install() {
    home=$1
    bin_dir=$2
    output=$3
    release=$4
    shift 4
    mkdir -p "$home"
    env -u ZSH -u ZSH_CUSTOM -u PISOLINO_BASH_PLUGIN HOME="$home" \
        PISOLINO_BIN_DIR="$bin_dir" \
        PISOLINO_RELEASE_URL="file://$release" "$@" \
        sh "$root/install.sh" > "$output" 2>&1
}

agents_bin="$temporary_dir/agents-bin"
mkdir -p "$agents_bin"
for agent in codex omp claude pi opencode; do
    printf '#!/bin/sh\n' > "$agents_bin/$agent"
    chmod 755 "$agents_bin/$agent"
done

check_bash_plugin() {
    plugin=$1
    if ! command -v bash >/dev/null 2>&1; then
        echo "skipping bash plugin check: bash not installed" >&2
        return 0
    fi
    for agent in codex omp claude pi opencode; do
        env -u PISOLINO_DISABLED_AGENTS PATH="$agents_bin:$PATH" \
            bash -c 'source "$1"; declare -F "$2" > /dev/null' _ "$plugin" "$agent" ||
            fail "installed bash plugin does not define $agent"
    done
}

check_zsh_plugin() {
    plugin=$1
    if ! command -v zsh >/dev/null 2>&1; then
        echo "skipping zsh plugin check: zsh not installed" >&2
        return 0
    fi
    for agent in codex omp claude pi opencode; do
        env -u PISOLINO_DISABLED_AGENTS PATH="$agents_bin:$PATH" \
            zsh -c 'source "$1"; (( ${+functions[$2]} ))' _ "$plugin" "$agent" ||
            fail "installed zsh plugin does not define $agent"
    done
}

home="$temporary_dir/home-bash"
bin_dir="$home/.local/bin"
bash_plugin="$home/.local/share/pisolino/pisolino.bash"
output="$temporary_dir/no-zsh-output"
run_install "$home" "$bin_dir" "$output" "$release_dir"

[ -x "$bin_dir/pisolino" ] || fail "binary was not installed"
[ -f "$bash_plugin" ] || fail "bash plugin was not installed"
[ ! -e "$home/.oh-my-zsh/custom/plugins/pisolino" ] ||
    fail "zsh plugin was installed without Oh My Zsh"
command grep -q "$bash_plugin" "$output" || fail "bash source line was not printed"
check_bash_plugin "$bash_plugin"

home="$temporary_dir/home-zsh"
zsh_root="$home/.oh-my-zsh"
mkdir -p "$zsh_root/custom"
bin_dir="$home/.local/bin"
bash_plugin="$home/.local/share/pisolino/custom.bash"
output="$temporary_dir/zsh-output"
run_install "$home" "$bin_dir" "$output" "$release_dir" \
    "PISOLINO_BASH_PLUGIN=$bash_plugin" "ZSH=$zsh_root"

plugin_dir="$zsh_root/custom/plugins/pisolino"
[ -x "$bin_dir/pisolino" ] || fail "binary was not installed with Oh My Zsh"
[ -f "$plugin_dir/pisolino.plugin.zsh" ] || fail "zsh plugin entry point was not installed"
[ -f "$plugin_dir/shells/zsh/pisolino.plugin.zsh" ] || fail "zsh shell plugin was not installed"
command grep -q 'plugins=' "$output" || fail "zsh next step was not printed"
check_zsh_plugin "$plugin_dir/pisolino.plugin.zsh"
check_bash_plugin "$bash_plugin"

home="$temporary_dir/home-legacy"
bin_dir="$home/.local/bin"
output="$temporary_dir/legacy-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$legacy_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "pre-bash archive was accepted"
[ ! -e "$bin_dir" ] || fail "pre-bash archive created the binary directory"
[ ! -e "$bin_dir/pisolino" ] || fail "pre-bash archive installed the binary"
[ ! -e "$home/.local/share/pisolino/pisolino.bash" ] ||
    fail "pre-bash archive installed a bash plugin"
command grep -q 'bash support' "$output" || fail "pre-bash archive error was unclear"

home="$temporary_dir/home-mismatch"
bin_dir="$home/.local/bin"
output="$temporary_dir/mismatch-output"
result_status=0
run_install "$home" "$bin_dir" "$output" "$mismatch_dir" || result_status=$?
[ "$result_status" -ne 0 ] || fail "mismatched checksum was accepted"
[ ! -e "$bin_dir" ] || fail "mismatched checksum created the binary directory"
[ ! -e "$bin_dir/pisolino" ] || fail "mismatched checksum installed the binary"
[ ! -e "$home/.local/share/pisolino/pisolino.bash" ] ||
    fail "mismatched checksum installed a bash plugin"
command grep -q 'checksum mismatch' "$output" ||
    fail "mismatched checksum error was unclear"

echo "pisolino installer tests passed"
