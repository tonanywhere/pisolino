#!/usr/bin/env zsh

if (( $# > 0 )) && [[ $1 == --minutes ]]; then
  printf '%s\0' "$@" > "$PISOLINO_TEST_RECORD"
  print -rn -- "${HERDR_AGENT-}" > "$PISOLINO_TEST_AGENT"
  exit 0
fi

set -eu
unset PISOLINO_SHELLSAVER_ROOT

test_dir="${0:A:h}"
plugin="${test_dir:h}/pisolino.plugin.zsh"
temporary_dir="$(mktemp -d)"
trap 'command rm -rf -- "$temporary_dir"' EXIT

export PISOLINO_TEST_RECORD="$temporary_dir/actual"
export PISOLINO_TEST_AGENT="$temporary_dir/agent"
unset HERDR_ENV HERDR_AGENT
export PISOLINO_BIN="$0"
export ZSH="$temporary_dir/zsh root"
export PISOLINO_MINUTES='7 minutes'
export PISOLINO_SHELLSAVER=false
export PISOLINO_SCENE='quiet room'

source "$plugin"
codex -m 'two words' 'semi; $HOME `tick`'

printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- codex -m 'two words' 'semi; $HOME `tick`' > "$temporary_dir/expected"
if ! command cmp -s "$temporary_dir/expected" "$PISOLINO_TEST_RECORD"; then
  print -u2 -- 'pisolino test failed: helper arguments did not match'
  exit 1
fi
export PISOLINO_TEST_RECORD="$temporary_dir/omp-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/omp-agent"
omp --model 'value with spaces' 'quoted "value"' '' '--version'
printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- omp --model 'value with spaces' 'quoted "value"' '' '--version' > "$temporary_dir/omp-expected"
if ! command cmp -s "$temporary_dir/omp-expected" "$PISOLINO_TEST_RECORD"; then
  print -u2 -- 'pisolino test failed: OMP helper arguments did not match'
  exit 1
fi
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != omp ]]; then
  print -u2 -- "pisolino test failed: OMP Herdr agent hint was $agent_hint"
  exit 1
fi

export HERDR_ENV=1
omp --version
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != omp ]]; then
  print -u2 -- "pisolino test failed: OMP metadata was $agent_hint"
  exit 1
fi
unset HERDR_ENV
export HERDR_ENV=1
codex -m 'two words'
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != codex ]]; then
  print -u2 -- "pisolino test failed: Herdr agent hint was $agent_hint"
  exit 1
fi
unset HERDR_ENV

unset PISOLINO_BIN
typeset -g _PISOLINO_PLUGIN_DIR="$temporary_dir/no helper"
error_file="$temporary_dir/missing-helper-error"
if codex > /dev/null 2> "$error_file"; then
  print -u2 -- 'pisolino test failed: missing helper returned success'
  exit 1
else
  result_status=$?
fi
if (( result_status != 127 )) || ! command grep -q 'helper is missing or not executable' "$error_file"; then
  print -u2 -- 'pisolino test failed: missing helper error was unclear'
  exit 1
fi

print -- 'pisolino plugin tests passed'
