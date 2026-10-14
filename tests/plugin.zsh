#!/usr/bin/env zsh

if (( $# > 0 )) && [[ $1 == --minutes ]]; then
  printf '%s\0' "$@" > "$AGENT_IDLE_TEST_RECORD"
  print -rn -- "${HERDR_AGENT-}" > "$AGENT_IDLE_TEST_AGENT"
  exit 0
fi

set -eu
unset AGENT_IDLE_SHELLSAVER_ROOT

test_dir="${0:A:h}"
plugin="${test_dir:h}/agent-idle.plugin.zsh"
temporary_dir="$(mktemp -d)"
trap 'command rm -rf -- "$temporary_dir"' EXIT

export AGENT_IDLE_TEST_RECORD="$temporary_dir/actual"
export AGENT_IDLE_TEST_AGENT="$temporary_dir/agent"
unset HERDR_ENV HERDR_AGENT
export AGENT_IDLE_BIN="$0"
export ZSH="$temporary_dir/zsh root"
export AGENT_IDLE_MINUTES='7 minutes'
export AGENT_IDLE_SHELLSAVER=false
export AGENT_IDLE_SCENE='quiet room'

source "$plugin"
codex -m 'two words' 'semi; $HOME `tick`'

printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- codex -m 'two words' 'semi; $HOME `tick`' > "$temporary_dir/expected"
if ! command cmp -s "$temporary_dir/expected" "$AGENT_IDLE_TEST_RECORD"; then
  print -u2 -- 'agent-idle test failed: helper arguments did not match'
  exit 1
fi
export HERDR_ENV=1
codex -m 'two words'
agent_hint="$(<"$AGENT_IDLE_TEST_AGENT")"
if [[ "$agent_hint" != codex ]]; then
  print -u2 -- "agent-idle test failed: Herdr agent hint was $agent_hint"
  exit 1
fi
unset HERDR_ENV

unset AGENT_IDLE_BIN
typeset -g _AGENT_IDLE_PLUGIN_DIR="$temporary_dir/no helper"
error_file="$temporary_dir/missing-helper-error"
if codex > /dev/null 2> "$error_file"; then
  print -u2 -- 'agent-idle test failed: missing helper returned success'
  exit 1
else
  result_status=$?
fi
if (( result_status != 127 )) || ! command grep -q 'helper is missing or not executable' "$error_file"; then
  print -u2 -- 'agent-idle test failed: missing helper error was unclear'
  exit 1
fi

print -- 'agent-idle plugin tests passed'
