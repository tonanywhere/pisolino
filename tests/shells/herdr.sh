#!/bin/sh

set -eu

test_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
root=$(CDPATH= cd -- "$test_dir/../.." && pwd)
launcher="$root/shells/herdr/pisolino-shell"
release_binary="$root/target/release/pisolino"
temporary_dir=$(mktemp -d)
trap 'command rm -rf -- "$temporary_dir"' EXIT
trap 'exit 1' HUP INT TERM

fail() {
  printf 'pisolino herdr shell test failed: %s\n' "$*" >&2
  exit 1
}

[ -x "$release_binary" ] ||
  fail "build the release binary first: $release_binary"
[ -x "$launcher" ] || fail "missing launcher: $launcher"

zsh_binary=$(command -v zsh || true)
bash_binary=$(command -v bash || true)

home="$temporary_dir/home"
bin_dir="$temporary_dir/bin"
agent_dir="$temporary_dir/agents"
report="$temporary_dir/report"
stdout_file="$temporary_dir/stdout"
stderr_file="$temporary_dir/stderr"
custom="$temporary_dir/custom"
failure_dir="$temporary_dir/failure"
mkdir -p "$home" "$bin_dir" "$agent_dir" "$custom" "$failure_dir"

for agent in codex omp claude pi opencode; do
  printf '#!/bin/sh\n' > "$agent_dir/$agent"
  command chmod 755 "$agent_dir/$agent"
done

printf '#!/bin/sh\nexec "%s" "$@"\n' "$release_binary" > "$bin_dir/pisolino"
command chmod 755 "$bin_dir/pisolino"

if [ -n "$zsh_binary" ]; then
  printf '#!/bin/sh\nexec "%s" -d -i -c "$PISOLINO_TEST_REPORT_COMMAND"\n' "$zsh_binary" > "$bin_dir/zsh"
  command chmod 755 "$bin_dir/zsh"
fi

if [ -n "$bash_binary" ]; then
  printf '#!/bin/sh\nexec "%s" --noprofile "$@" -i -c "$PISOLINO_TEST_REPORT_COMMAND"\n' "$bash_binary" > "$bin_dir/bash"
  command chmod 755 "$bin_dir/bash"
fi

printf '#!/bin/sh\nprintf "fish=ran\\n" > "$PISOLINO_TEST_REPORT"\nprintf "args=%%s\\n" "$#" >> "$PISOLINO_TEST_REPORT"\nprintf "zdotdir=%%s\\n" "${ZDOTDIR-<unset>}" >> "$PISOLINO_TEST_REPORT"\nprintf "pisolino_bin=%%s\\n" "${PISOLINO_BIN-<unset>}" >> "$PISOLINO_TEST_REPORT"\nprintf "herdr_agent=%%s\\n" "${HERDR_AGENT-<unset>}" >> "$PISOLINO_TEST_REPORT"\n' > "$bin_dir/fish"
command chmod 755 "$bin_dir/fish"

printf '#!/bin/sh\nprintf "init failed\\n" >&2\nexit 1\n' > "$failure_dir/pisolino"
command chmod 755 "$failure_dir/pisolino"

test_path="$bin_dir:$agent_dir:/usr/bin:/bin"

zsh_report='
{
  print -r -- "zshenv=${USER_ZSHENV-<unset>}"
  print -r -- "home_zshenv=${HOME_ZSHENV-<unset>}"
  print -r -- "zshrc=${USER_ZSHRC-<unset>}"
  print -r -- "home_zshrc=${HOME_ZSHRC-<unset>}"
  print -r -- "zdotdir=${ZDOTDIR-<unset>}"
  print -r -- "codex=$(whence -w codex)"
  print -r -- "pisolino_vars=$(command env | command grep -c "^PISOLINO_HERDR")"
  print -r -- "herdr_agent=${HERDR_AGENT-<unset>}"
} > "$PISOLINO_TEST_REPORT"
'

bash_report='
{
  printf "bashrc=%s\n" "${USER_BASHRC-<unset>}"
  printf "codex=%s\n" "$(type -t codex)"
  printf "pisolino_vars=%s\n" "$(command env | command grep -c "^PISOLINO_HERDR")"
  printf "herdr_agent=%s\n" "${HERDR_AGENT-<unset>}"
} > "$PISOLINO_TEST_REPORT"
'

field() {
  command sed -n "s/^$1=//p" "$report" | tail -n 1
}

expect_field() {
  actual=$(field "$1")
  [ "$actual" = "$2" ] || fail "$3: $1 was '$actual', expected '$2'"
}

expect_not_function() {
  actual=$(field "$1")
  [ -n "$actual" ] || fail "$2: $1 was empty"
  case $actual in
  *function*) fail "$2: $1 was '$actual'" ;;
  esac
}

expect_clean_vars() {
  expect_field pisolino_vars 0 "$1"
  expect_field herdr_agent '<unset>' "$1"
}

expect_bash_stderr_clean() {
  if command grep -v -E 'cannot set terminal process group|no job control in this shell|To run a command as administrator|See "man sudo_root" for details' "$stderr_file" | command grep -q .; then
    fail "$1: unexpected bash stderr: $(command cat "$stderr_file")"
  fi
}

run_launcher() {
  report_command=$1
  shift
  : > "$report"
  status=0
  /usr/bin/env -i HOME="$home" PATH="${launcher_path:-$test_path}" \
    TMPDIR="$temporary_dir" HERDR_ENV=1 \
    PISOLINO_TEST_REPORT="$report" \
    PISOLINO_TEST_REPORT_COMMAND="$report_command" \
    "$@" \
    sh "$launcher" > "$stdout_file" 2> "$stderr_file" || status=$?
  if [ "$status" -ne 0 ]; then
    fail "launcher exited $status: $(command cat "$stderr_file")"
  fi
}

write_zsh_home() {
  printf 'export USER_ZSHENV=1\n' > "$home/.zshenv"
  printf 'export USER_ZSHRC=1\n' > "$home/.zshrc"
}

write_bash_home() {
  printf 'export USER_BASHRC=1\n' > "$home/.bashrc"
}

if [ -n "$zsh_binary" ]; then
  write_zsh_home
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh"
  expect_field zshenv 1 "default zsh"
  expect_field zshrc 1 "default zsh"
  expect_field zdotdir '<unset>' "default zsh"
  expect_field codex 'codex: function' "default zsh"
  expect_clean_vars "default zsh"
  [ ! -s "$stderr_file" ] || fail "default zsh wrote to stderr: $(command cat "$stderr_file")"

  printf 'export USER_ZSHENV=1\nZDOTDIR=%s\n' "$custom" > "$home/.zshenv"
  printf 'export USER_ZSHRC=1\n' > "$custom/.zshrc"
  printf 'export HOME_ZSHRC=1\n' > "$home/.zshrc"
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh"
  expect_field zshenv 1 "custom ZDOTDIR in .zshenv"
  expect_field zshrc 1 "custom ZDOTDIR in .zshenv"
  expect_field home_zshrc '<unset>' "custom ZDOTDIR in .zshenv"
  expect_field zdotdir "$custom" "custom ZDOTDIR in .zshenv"
  expect_field codex 'codex: function' "custom ZDOTDIR in .zshenv"
  expect_clean_vars "custom ZDOTDIR in .zshenv"

  printf 'export USER_ZSHENV=1\n' > "$custom/.zshenv"
  printf 'export USER_ZSHRC=1\n' > "$custom/.zshrc"
  printf 'export HOME_ZSHENV=1\n' > "$home/.zshenv"
  printf 'export HOME_ZSHRC=1\n' > "$home/.zshrc"
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh" "ZDOTDIR=$custom"
  expect_field zshenv 1 "custom ZDOTDIR in the environment"
  expect_field home_zshenv '<unset>' "custom ZDOTDIR in the environment"
  expect_field zshrc 1 "custom ZDOTDIR in the environment"
  expect_field home_zshrc '<unset>' "custom ZDOTDIR in the environment"
  expect_field zdotdir "$custom" "custom ZDOTDIR in the environment"
  expect_field codex 'codex: function' "custom ZDOTDIR in the environment"
  expect_clean_vars "custom ZDOTDIR in the environment"

  write_zsh_home
  printf 'export USER_ZSHRC=1\neval "$(pisolino init zsh)"\n' > "$home/.zshrc"
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh"
  expect_field zshrc 1 "rc already evaluates pisolino init in zsh"
  expect_field codex 'codex: function' "rc already evaluates pisolino init in zsh"
  expect_clean_vars "rc already evaluates pisolino init in zsh"
  [ ! -s "$stderr_file" ] ||
    fail "evaluating pisolino init twice in zsh wrote to stderr: $(command cat "$stderr_file")"

  write_zsh_home
  launcher_path="$agent_dir:/usr/bin:/bin"
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh"
  unset launcher_path
  expect_field zshenv 1 "missing pisolino"
  expect_field zshrc 1 "missing pisolino"
  expect_field zdotdir '<unset>' "missing pisolino"
  expect_not_function codex "missing pisolino"
  expect_clean_vars "missing pisolino"
  [ ! -s "$stderr_file" ] || fail "missing pisolino wrote to stderr: $(command cat "$stderr_file")"

  write_zsh_home
  launcher_path="$failure_dir:$agent_dir:/usr/bin:/bin"
  run_launcher "$zsh_report" "SHELL=$bin_dir/zsh"
  unset launcher_path
  expect_field zshenv 1 "failing pisolino init"
  expect_field zshrc 1 "failing pisolino init"
  expect_field zdotdir '<unset>' "failing pisolino init"
  expect_not_function codex "failing pisolino init"
  expect_clean_vars "failing pisolino init"
  command grep -q 'init failed' "$stderr_file" ||
    fail "failing pisolino init did not report its error"
else
  printf 'skipping zsh Herdr shell checks: zsh not installed\n' >&2
fi

if [ -n "$bash_binary" ]; then
  write_bash_home
  run_launcher "$bash_report" "SHELL=$bin_dir/bash"
  expect_field bashrc 1 "bash"
  expect_field codex function "bash"
  expect_clean_vars "bash"

  printf 'export USER_BASHRC=1\neval "$(pisolino init bash)"\n' > "$home/.bashrc"
  run_launcher "$bash_report" "SHELL=$bin_dir/bash"
  expect_field bashrc 1 "rc already evaluates pisolino init in bash"
  expect_field codex function "rc already evaluates pisolino init in bash"
  expect_clean_vars "rc already evaluates pisolino init in bash"
  expect_bash_stderr_clean "rc already evaluates pisolino init in bash"

  write_bash_home
  launcher_path="$agent_dir:/usr/bin:/bin"
  run_launcher "$bash_report" "SHELL=$bin_dir/bash"
  unset launcher_path
  expect_field bashrc 1 "missing pisolino in bash"
  expect_not_function codex "missing pisolino in bash"
  expect_clean_vars "missing pisolino in bash"

  write_bash_home
  launcher_path="$failure_dir:$agent_dir:/usr/bin:/bin"
  run_launcher "$bash_report" "SHELL=$bin_dir/bash"
  unset launcher_path
  expect_field bashrc 1 "failing pisolino init in bash"
  expect_not_function codex "failing pisolino init in bash"
  expect_clean_vars "failing pisolino init in bash"
  command grep -q 'init failed' "$stderr_file" ||
    fail "failing pisolino init in bash did not report its error"
else
  printf 'skipping bash Herdr shell checks: bash not installed\n' >&2
fi

run_launcher "$zsh_report" "SHELL=$bin_dir/fish"
expect_field fish ran "unknown shell"
expect_field args 0 "unknown shell"
expect_field zdotdir '<unset>' "unknown shell"
expect_field pisolino_bin '<unset>' "unknown shell"
expect_field herdr_agent '<unset>' "unknown shell"

: > "$report"
status=0
/usr/bin/env -i HOME="$home" PATH="$test_path" TMPDIR="$temporary_dir" HERDR_ENV=1 \
  PISOLINO_TEST_REPORT="$report" SHELL= \
  sh "$launcher" > "$stdout_file" 2> "$stderr_file" <<'EOF' || status=$?
printf 'sh=1\n' > "$PISOLINO_TEST_REPORT"
printf 'zdotdir=%s\n' "${ZDOTDIR-<unset>}" >> "$PISOLINO_TEST_REPORT"
printf 'pisolino_bin=%s\n' "${PISOLINO_BIN-<unset>}" >> "$PISOLINO_TEST_REPORT"
printf 'herdr_agent=%s\n' "${HERDR_AGENT-<unset>}" >> "$PISOLINO_TEST_REPORT"
EOF
[ "$status" -eq 0 ] ||
  fail "empty SHELL launcher exited $status: $(command cat "$stderr_file")"
expect_field sh 1 "empty SHELL"
expect_field zdotdir '<unset>' "empty SHELL"
expect_field pisolino_bin '<unset>' "empty SHELL"
expect_field herdr_agent '<unset>' "empty SHELL"

: > "$report"
status=0
timeout 10 /usr/bin/env -i HOME="$home" PATH="$test_path" TMPDIR="$temporary_dir" HERDR_ENV=1 \
  PISOLINO_TEST_REPORT="$report" SHELL="$launcher" \
  sh "$launcher" > "$stdout_file" 2> "$stderr_file" <<'EOF' || status=$?
printf 'sh=1\n' > "$PISOLINO_TEST_REPORT"
printf 'zdotdir=%s\n' "${ZDOTDIR-<unset>}" >> "$PISOLINO_TEST_REPORT"
printf 'pisolino_bin=%s\n' "${PISOLINO_BIN-<unset>}" >> "$PISOLINO_TEST_REPORT"
printf 'herdr_agent=%s\n' "${HERDR_AGENT-<unset>}" >> "$PISOLINO_TEST_REPORT"
EOF
if [ "$status" -eq 124 ]; then
  fail "launcher SHELL loop timed out"
fi
[ "$status" -eq 0 ] ||
  fail "launcher SHELL loop exited $status: $(command cat "$stderr_file")"
expect_field sh 1 "SHELL is the launcher"
expect_field zdotdir '<unset>' "SHELL is the launcher"
expect_field pisolino_bin '<unset>' "SHELL is the launcher"
expect_field herdr_agent '<unset>' "SHELL is the launcher"

printf 'pisolino herdr shell tests passed\n'
