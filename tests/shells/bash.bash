#!/usr/bin/env bash

if [ "${PISOLINO_TEST_STUB:-}" = 1 ]; then
  if [ "${1:-}" != -- ]; then
    printf 'pisolino test failed: helper must be called as -- <agent> <args...>: %s\n' "$*" >&2
    exit 1
  fi
  printf '%s\0' "$@" > "$PISOLINO_TEST_RECORD"
  printf '%s' "${HERDR_AGENT-}" > "$PISOLINO_TEST_AGENT"
  printf '%s\0' \
    "${PISOLINO_MINUTES-<unset>}" \
    "${PISOLINO_SHELLSAVER-<unset>}" \
    "${PISOLINO_SHELLSAVER_ROOT-<unset>}" \
    "${ZSH-<unset>}" > "$PISOLINO_TEST_ENV"
  exit 0
fi

set -eu

test_dir="$(CDPATH= cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
test_file="$test_dir/$(basename -- "${BASH_SOURCE[0]}")"
plugin="$test_dir/../../shells/bash/pisolino.bash"
temporary_dir="$(mktemp -d)"
trap 'command rm -rf -- "$temporary_dir"' EXIT

export PISOLINO_TEST_RECORD="$temporary_dir/actual"
export PISOLINO_TEST_AGENT="$temporary_dir/agent"
export PISOLINO_TEST_ENV="$temporary_dir/env"
export PISOLINO_TEST_STUB=1
unset HERDR_ENV HERDR_AGENT
export PISOLINO_BIN="$test_file"
export ZSH="$temporary_dir/zsh root"
export PISOLINO_MINUTES='7 minutes'
export PISOLINO_SHELLSAVER=static
export PISOLINO_SHELLSAVER_ROOT="$temporary_dir/shellsaver root"
agents_bin="$temporary_dir/agents-bin"
command mkdir -p "$agents_bin"
for agent in codex omp claude pi opencode; do
  printf '#!/bin/sh\n' > "$agents_bin/$agent"
  command chmod 755 "$agents_bin/$agent"
done
export PATH="$agents_bin:$PATH"

source "$plugin"

hostile_args=(--model 'value with spaces' 'quoted "value"' 'literal $HOME' '`tick`' '' '--version')
for agent in codex omp claude pi opencode; do
  export PISOLINO_TEST_RECORD="$temporary_dir/$agent-actual"
  export PISOLINO_TEST_AGENT="$temporary_dir/$agent-agent"
  export PISOLINO_TEST_ENV="$temporary_dir/$agent-env"
  "$agent" "${hostile_args[@]}"

  printf '%s\0' -- "$agent" "${hostile_args[@]}" > "$temporary_dir/$agent-expected"
  if ! command cmp -s "$temporary_dir/$agent-expected" "$PISOLINO_TEST_RECORD"; then
    printf 'pisolino test failed: %s helper arguments did not match\n' "$agent" >&2
    exit 1
  fi

  agent_hint="$(<"$PISOLINO_TEST_AGENT")"
  if [ "$agent_hint" != "$agent" ]; then
    printf 'pisolino test failed: %s Herdr agent hint was %s\n' "$agent" "$agent_hint" >&2
    exit 1
  fi

  printf '%s\0' "$PISOLINO_MINUTES" "$PISOLINO_SHELLSAVER" \
    "$PISOLINO_SHELLSAVER_ROOT" "$ZSH" > "$temporary_dir/$agent-expected-env"
  if ! command cmp -s "$temporary_dir/$agent-expected-env" "$PISOLINO_TEST_ENV"; then
    printf 'pisolino test failed: %s environment did not reach the helper\n' "$agent" >&2
    exit 1
  fi
done

if [ -n "${HERDR_AGENT-}" ]; then
  printf 'pisolino test failed: HERDR_AGENT leaked into the caller shell\n' >&2
  exit 1
fi

if ! bash --noprofile --norc -ic '
  alias codex="echo C" omp="echo O" claude="echo L" pi="echo P" opencode="echo X"
  source "$1"
  for name in codex omp claude pi opencode; do
    declare -F "$name" > /dev/null || exit 1
  done
' _ "$plugin" > /dev/null 2>&1; then
  printf 'pisolino test failed: agent aliases broke plugin loading\n' >&2
  exit 1
fi

path_dir="$temporary_dir/bin"
command mkdir -p "$path_dir"
command ln -s "$test_file" "$path_dir/pisolino"
export PATH="$path_dir:$PATH"
unset PISOLINO_BIN

for agent in codex omp claude pi opencode; do
  export PISOLINO_TEST_RECORD="$temporary_dir/path-$agent-actual"
  export PISOLINO_TEST_AGENT="$temporary_dir/path-$agent-agent"
  "$agent" --version
  if [ ! -f "$PISOLINO_TEST_RECORD" ] || [ "$(<"$PISOLINO_TEST_AGENT")" != "$agent" ]; then
    printf 'pisolino test failed: %s helper on PATH was not used\n' "$agent" >&2
    exit 1
  fi
done

export PISOLINO_BIN="$temporary_dir/no helper/pisolino"
result_status=0
codex > /dev/null 2>&1 || result_status=$?
if [ "$result_status" -ne 127 ]; then
  printf 'pisolino test failed: PISOLINO_BIN did not override PATH\n' >&2
  exit 1
fi

unset PISOLINO_BIN
pisolino() { :; }
saved_path="$PATH"
PATH="$temporary_dir/no path"
error_file="$temporary_dir/missing-helper-error"
if codex > /dev/null 2> "$error_file"; then
  printf 'pisolino test failed: missing helper returned success\n' >&2
  exit 1
else
  result_status=$?
fi
PATH="$saved_path"
unset -f pisolino
if [ "$result_status" -ne 127 ] || ! command grep -q 'set PISOLINO_BIN or put pisolino on PATH' "$error_file"; then
  printf 'pisolino test failed: missing helper error was unclear\n' >&2
  exit 1
fi

export PISOLINO_BIN="$temporary_dir/not executable"
: > "$PISOLINO_BIN"
error_file="$temporary_dir/not-executable-error"
if codex > /dev/null 2> "$error_file"; then
  printf 'pisolino test failed: non-executable helper returned success\n' >&2
  exit 1
else
  result_status=$?
fi
if [ "$result_status" -ne 127 ] || ! command grep -q 'helper is not executable' "$error_file"; then
  printf 'pisolino test failed: non-executable helper error was unclear\n' >&2
  exit 1
fi

only_codex_bin="$temporary_dir/only-codex-bin"
command mkdir -p "$only_codex_bin"
printf '#!/bin/sh\n' > "$only_codex_bin/codex"
command chmod 755 "$only_codex_bin/codex"
(
  PATH="$only_codex_bin"
  unset -f codex omp claude pi opencode
  source "$plugin"
  if ! declare -F codex > /dev/null; then
    printf 'pisolino test failed: installed agent codex was not wrapped\n' >&2
    exit 1
  fi
  for missing in omp claude pi opencode; do
    if declare -F "$missing" > /dev/null; then
      printf 'pisolino test failed: uninstalled agent %s was wrapped\n' "$missing" >&2
      exit 1
    fi
  done
) || exit 1

printf '%s\n' 'pisolino bash plugin tests passed'
