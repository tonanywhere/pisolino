#!/usr/bin/env bash

if [ "${PISOLINO_TEST_STUB:-}" = 1 ]; then
  if [ "${1:-}" != -- ]; then
    printf 'pisolino test failed: helper must be called as -- <agent> <args...>: %s\n' "$*" >&2
    exit 1
  fi
  printf '%s\0' "$@" > "$PISOLINO_TEST_RECORD"
  printf '%s' "${HERDR_AGENT-<unset>}" > "$PISOLINO_TEST_AGENT"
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
unset HERDR_ENV HERDR_AGENT PISOLINO_DISABLED_AGENTS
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

release_binary="$test_dir/../../target/release/pisolino"
if [ ! -x "$release_binary" ]; then
  printf 'pisolino test failed: build the release binary first: %s\n' "$release_binary" >&2
  exit 1
fi

eval_error="$temporary_dir/eval-error"
(
  cd -- "$temporary_dir"
  env -u PISOLINO_BIN -u PISOLINO_TEST_STUB -u PISOLINO_DISABLED_AGENTS \
    -u HERDR_ENV -u HERDR_AGENT -u PISOLINO_SHELLSAVER_ROOT \
    PATH="$agents_bin:$PATH" \
    bash --noprofile --norc -c '
      set -eu
      wrapper="$("$1" init bash 2> "$2")"
      eval "$wrapper" 2>> "$2"
      wrapper="$("$1" init bash 2>> "$2")"
      eval "$wrapper" 2>> "$2"
      for agent in codex omp claude pi opencode; do
        declare -F "$agent" > /dev/null ||
          { printf "eval did not define %s\n" "$agent" >&2; exit 1; }
      done
      if [ -s "$2" ]; then
        printf "eval printed to stderr\n" >&2
        exit 1
      fi
    ' _ "$release_binary" "$eval_error"
) || {
  if [ -s "$eval_error" ]; then
    printf 'pisolino test failed: %s\n' "$(<"$eval_error")" >&2
  fi
  exit 1
}

source "$plugin"

hostile_args=(--model 'value with spaces' 'quoted "value"' 'literal $HOME' '`tick`' '' '--version')
for herdr_env in 1 unset; do
  if [ "$herdr_env" = 1 ]; then
    export HERDR_ENV=1
  else
    unset HERDR_ENV
  fi
  for agent in codex omp claude pi opencode; do
    export PISOLINO_TEST_RECORD="$temporary_dir/$agent-$herdr_env-actual"
    export PISOLINO_TEST_AGENT="$temporary_dir/$agent-$herdr_env-agent"
    export PISOLINO_TEST_ENV="$temporary_dir/$agent-$herdr_env-env"
    command rm -f -- "$PISOLINO_TEST_RECORD" "$PISOLINO_TEST_AGENT" "$PISOLINO_TEST_ENV"
    "$agent" "${hostile_args[@]}"
    if [ "$herdr_env" = 1 ] && [ "${HERDR_ENV-}" != 1 ]; then
      printf 'pisolino test failed: %s changed HERDR_ENV in the caller shell\n' "$agent" >&2
      exit 1
    fi

    printf '%s\0' -- "$agent" "${hostile_args[@]}" > "$temporary_dir/$agent-$herdr_env-expected"
    if ! command cmp -s "$temporary_dir/$agent-$herdr_env-expected" "$PISOLINO_TEST_RECORD"; then
      printf 'pisolino test failed: %s helper arguments did not match (HERDR_ENV=%s)\n' "$agent" "$herdr_env" >&2
      exit 1
    fi

    if [ "$herdr_env" = 1 ]; then
      expected_hint="$agent"
    else
      expected_hint='<unset>'
    fi
    agent_hint="$(<"$PISOLINO_TEST_AGENT")"
    if [ "$agent_hint" != "$expected_hint" ]; then
      printf 'pisolino test failed: %s Herdr agent hint was %s (HERDR_ENV=%s)\n' "$agent" "$agent_hint" "$herdr_env" >&2
      exit 1
    fi

    printf '%s\0' "$PISOLINO_MINUTES" "$PISOLINO_SHELLSAVER" \
      "$PISOLINO_SHELLSAVER_ROOT" "$ZSH" > "$temporary_dir/$agent-$herdr_env-expected-env"
    if ! command cmp -s "$temporary_dir/$agent-$herdr_env-expected-env" "$PISOLINO_TEST_ENV"; then
      printf 'pisolino test failed: %s environment did not reach the helper (HERDR_ENV=%s)\n' "$agent" "$herdr_env" >&2
      exit 1
    fi
  done
done

if [ -n "${HERDR_AGENT+x}" ]; then
  printf 'pisolino test failed: HERDR_AGENT leaked into the caller shell\n' >&2
  exit 1
fi
if [ -n "${HERDR_ENV+x}" ]; then
  printf 'pisolino test failed: HERDR_ENV leaked into the caller shell\n' >&2
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/gate-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/gate-agent"
export PISOLINO_TEST_ENV="$temporary_dir/gate-env"

check_hint() {
  local expected="$1" label="$2" actual
  command rm -f -- "$PISOLINO_TEST_RECORD" "$PISOLINO_TEST_AGENT" "$PISOLINO_TEST_ENV"
  codex --version
  actual="$(<"$PISOLINO_TEST_AGENT")"
  if [ "$actual" != "$expected" ]; then
    printf 'pisolino test failed: %s hint was %s\n' "$label" "$actual" >&2
    exit 1
  fi
}

export HERDR_ENV=
check_hint '<unset>' 'empty HERDR_ENV'
export HERDR_ENV=10
check_hint '<unset>' 'HERDR_ENV=10'
export HERDR_ENV=true
check_hint '<unset>' 'HERDR_ENV=true'
export HERDR_ENV=1
export HERDR_AGENT=other
check_hint codex 'HERDR_ENV=1 with an inherited hint'
unset HERDR_AGENT HERDR_ENV
export HERDR_AGENT=user
check_hint user 'an inherited hint outside Herdr'
unset HERDR_AGENT HERDR_ENV
unset -f check_hint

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
export HERDR_ENV=1

for agent in codex omp claude pi opencode; do
  export PISOLINO_TEST_RECORD="$temporary_dir/path-$agent-actual"
  export PISOLINO_TEST_AGENT="$temporary_dir/path-$agent-agent"
  "$agent" --version
  if [ ! -f "$PISOLINO_TEST_RECORD" ] || [ "$(<"$PISOLINO_TEST_AGENT")" != "$agent" ]; then
    printf 'pisolino test failed: %s helper on PATH was not used\n' "$agent" >&2
    exit 1
  fi
done
unset HERDR_ENV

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

check_functions() {
  local label="$1" error_file="$2" agent listed body unwrapped
  shift 2
  if [ -s "$error_file" ]; then
    printf 'pisolino test failed: %s printed to stderr: %s\n' "$label" "$(<"$error_file")" >&2
    exit 1
  fi
  for agent in codex omp claude pi opencode; do
    unwrapped=0
    for listed in "$@"; do
      if [ "$listed" = "$agent" ]; then
        unwrapped=1
      fi
    done
    if [ "$unwrapped" -eq 1 ]; then
      if declare -F "$agent" > /dev/null; then
        printf 'pisolino test failed: %s left %s wrapped\n' "$label" "$agent" >&2
        exit 1
      fi
    elif ! declare -F "$agent" > /dev/null; then
      printf 'pisolino test failed: %s did not wrap %s\n' "$label" "$agent" >&2
      exit 1
    else
      body="$(declare -f "$agent")"
      case "$body" in
        *"_pisolino_run $agent"*) ;;
        *)
          printf 'pisolino test failed: %s wired %s to the wrong launcher\n' "$label" "$agent" >&2
          exit 1
          ;;
      esac
    fi
  done
}

error_file="$temporary_dir/disabled-list-error"
(
  unset -f codex omp claude pi opencode
  set -eu
  export PISOLINO_DISABLED_AGENTS='codex omp'
  source "$plugin" 2> "$error_file"
  check_functions 'a codex omp list' "$error_file" codex omp
) || exit 1

error_file="$temporary_dir/disabled-ifs-error"
(
  unset -f codex omp claude pi opencode
  IFS=,
  export PISOLINO_DISABLED_AGENTS=$'codex\tcodex\nomp'
  source "$plugin" 2> "$error_file"
  check_functions 'a tab, newline, and repeat list with hostile IFS' "$error_file" codex omp
) || exit 1

error_file="$temporary_dir/disabled-glob-error"
(
  unset -f codex omp claude pi opencode
  cd -- "$temporary_dir"
  : > codex
  : > omp
  export PISOLINO_DISABLED_AGENTS='foo * codex'
  source "$plugin" 2> "$error_file"
  check_functions 'unknown and glob-like names' "$error_file" codex
) || exit 1

error_file="$temporary_dir/disabled-resource-error"
(
  unset -f codex omp claude pi opencode
  unset PISOLINO_DISABLED_AGENTS
  source "$plugin" 2> "$error_file"
  check_functions 'a first load' "$error_file"
  export PISOLINO_DISABLED_AGENTS=codex
  source "$plugin" 2> "$error_file"
  check_functions 'a re-source with codex listed' "$error_file" codex
) || exit 1

error_file="$temporary_dir/disabled-user-function-error"
(
  unset -f codex omp claude pi opencode
  function codex { printf '%s\n' user-codex; }
  function codex-full { _pisolino_run codex --full-auto "$@"; }
  user_body="$(declare -f codex)"
  full_body="$(declare -f codex-full)"
  export PISOLINO_DISABLED_AGENTS='codex-full codex'
  source "$plugin" 2> "$error_file"
  if [ -s "$error_file" ]; then
    printf 'pisolino test failed: a user codex function printed to stderr: %s\n' "$(<"$error_file")" >&2
    exit 1
  fi
  if [ "$(declare -f codex)" != "$user_body" ]; then
    printf 'pisolino test failed: a user codex function was replaced or removed\n' >&2
    exit 1
  fi
  if [ "$(declare -f codex-full)" != "$full_body" ]; then
    printf 'pisolino test failed: an unknown listed name removed its user function\n' >&2
    exit 1
  fi
  for wrapped in omp claude pi opencode; do
    body="$(declare -f "$wrapped")"
    case "$body" in
      *"_pisolino_run $wrapped"*) ;;
      *)
        printf 'pisolino test failed: a user function with codex listed did not wrap %s\n' "$wrapped" >&2
        exit 1
        ;;
    esac
  done
) || exit 1

error_file="$temporary_dir/disabled-missing-agent-error"
empty_bin="$temporary_dir/empty-bin"
command mkdir -p "$empty_bin"
(
  unset -f codex omp claude pi opencode
  PATH="$empty_bin"
  set -eu
  function codex { _pisolino_run codex "$@"; }
  export PISOLINO_DISABLED_AGENTS=codex
  source "$plugin" 2> "$error_file"
  if [ -s "$error_file" ]; then
    printf 'pisolino test failed: a listed agent off PATH printed to stderr: %s\n' "$(<"$error_file")" >&2
    exit 1
  fi
  if declare -F codex > /dev/null; then
    printf 'pisolino test failed: a listed agent off PATH kept its wrapper\n' >&2
    exit 1
  fi
) || exit 1

error_file="$temporary_dir/disabled-unset-error"
(
  unset -f codex omp claude pi opencode
  unset PISOLINO_DISABLED_AGENTS
  set -u
  source "$plugin" 2> "$error_file"
  check_functions 'an unset list' "$error_file"
) || exit 1

error_file="$temporary_dir/disabled-empty-error"
(
  unset -f codex omp claude pi opencode
  export PISOLINO_DISABLED_AGENTS=
  source "$plugin" 2> "$error_file"
  check_functions 'an empty list' "$error_file"
) || exit 1

error_file="$temporary_dir/disabled-value-error"
(
  unset -f codex omp claude pi opencode
  PISOLINO_DISABLED_AGENTS='codex omp'
  source "$plugin" 2> "$error_file"
  check_functions 'a plain assignment' "$error_file" codex omp
  if [ "$PISOLINO_DISABLED_AGENTS" != 'codex omp' ]; then
    printf 'pisolino test failed: sourcing changed PISOLINO_DISABLED_AGENTS\n' >&2
    exit 1
  fi
  if [[ "$(declare -p PISOLINO_DISABLED_AGENTS)" == "declare -x"* ]]; then
    printf 'pisolino test failed: sourcing exported PISOLINO_DISABLED_AGENTS\n' >&2
    exit 1
  fi
) || exit 1

error_file="$temporary_dir/disabled-dash-name-error"
(
  unset -f codex omp claude pi opencode
  set -eu
  function -m { _pisolino_run x; }
  dash_body="$(declare -f -- -m)"
  export PISOLINO_DISABLED_AGENTS='-m'
  source "$plugin" 2> "$error_file"
  check_functions 'a dash-prefixed name' "$error_file"
  if [ "$(declare -f -- -m)" != "$dash_body" ]; then
    printf 'pisolino test failed: a dash-prefixed user function was removed\n' >&2
    exit 1
  fi
) || exit 1
unset -f check_functions

printf '%s\n' 'pisolino bash plugin tests passed'
