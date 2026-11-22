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

export PISOLINO_TEST_RECORD="$temporary_dir/pi-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/pi-agent"
pi --model 'value with spaces' 'quoted "value"' '' '--version'
printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- pi --model 'value with spaces' 'quoted "value"' '' '--version' > "$temporary_dir/pi-expected"
if ! command cmp -s "$temporary_dir/pi-expected" "$PISOLINO_TEST_RECORD"; then
  print -u2 -- 'pisolino test failed: pi helper arguments did not match'
  exit 1
fi
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != pi ]]; then
  print -u2 -- "pisolino test failed: pi Herdr agent hint was $agent_hint"
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/opencode-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/opencode-agent"
opencode --model 'value with spaces' 'quoted "value"' '' '--version'
printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- opencode --model 'value with spaces' 'quoted "value"' '' '--version' > "$temporary_dir/opencode-expected"
if ! command cmp -s "$temporary_dir/opencode-expected" "$PISOLINO_TEST_RECORD"; then
  print -u2 -- 'pisolino test failed: opencode helper arguments did not match'
  exit 1
fi
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != opencode ]]; then
  print -u2 -- "pisolino test failed: opencode Herdr agent hint was $agent_hint"
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/claude-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/claude-agent"
claude --model 'value with spaces' 'quoted "value"' '' '--version'
printf '%s\0' \
  --minutes '7 minutes' \
  --shellsaver false \
  --scene 'quiet room' \
  --zsh-root "$ZSH" \
  -- claude --model 'value with spaces' 'quoted "value"' '' '--version' > "$temporary_dir/claude-expected"
if ! command cmp -s "$temporary_dir/claude-expected" "$PISOLINO_TEST_RECORD"; then
  print -u2 -- 'pisolino test failed: Claude helper arguments did not match'
  exit 1
fi
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != claude ]]; then
  print -u2 -- "pisolino test failed: Claude Herdr agent hint was $agent_hint"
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
pi --version
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != pi ]]; then
  print -u2 -- "pisolino test failed: pi metadata was $agent_hint"
  exit 1
fi
unset HERDR_ENV
export HERDR_ENV=1
opencode --version
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != opencode ]]; then
  print -u2 -- "pisolino test failed: opencode metadata was $agent_hint"
  exit 1
fi
unset HERDR_ENV
export HERDR_ENV=1
claude --version
agent_hint="$(<"$PISOLINO_TEST_AGENT")"
if [[ "$agent_hint" != claude ]]; then
  print -u2 -- "pisolino test failed: Claude metadata was $agent_hint"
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

path_dir="$temporary_dir/bin"
command mkdir -p "$path_dir"
command ln -s "${0:A}" "$path_dir/pisolino"
export PATH="$path_dir:$PATH"
unset PISOLINO_BIN

export PISOLINO_TEST_RECORD="$temporary_dir/path-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/path-agent"
codex --version
if [[ ! -f "$PISOLINO_TEST_RECORD" ]] || [[ "$(<"$PISOLINO_TEST_AGENT")" != codex ]]; then
  print -u2 -- 'pisolino test failed: helper on PATH was not used'
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/path-omp-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/path-omp-agent"
omp --version
if [[ ! -f "$PISOLINO_TEST_RECORD" ]] || [[ "$(<"$PISOLINO_TEST_AGENT")" != omp ]]; then
  print -u2 -- 'pisolino test failed: OMP helper on PATH was not used'
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/path-pi-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/path-pi-agent"
pi --version
if [[ ! -f "$PISOLINO_TEST_RECORD" ]] || [[ "$(<"$PISOLINO_TEST_AGENT")" != pi ]]; then
  print -u2 -- 'pisolino test failed: pi helper on PATH was not used'
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/path-opencode-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/path-opencode-agent"
opencode --version
if [[ ! -f "$PISOLINO_TEST_RECORD" ]] || [[ "$(<"$PISOLINO_TEST_AGENT")" != opencode ]]; then
  print -u2 -- 'pisolino test failed: opencode helper on PATH was not used'
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/path-claude-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/path-claude-agent"
claude --version
if [[ ! -f "$PISOLINO_TEST_RECORD" ]] || [[ "$(<"$PISOLINO_TEST_AGENT")" != claude ]]; then
  print -u2 -- 'pisolino test failed: Claude helper on PATH was not used'
  exit 1
fi

export PISOLINO_BIN="$temporary_dir/no helper/pisolino"
result_status=0
codex > /dev/null 2>&1 || result_status=$?
if (( result_status != 127 )); then
  print -u2 -- 'pisolino test failed: PISOLINO_BIN did not override PATH'
  exit 1
fi

unset PISOLINO_BIN
saved_path=("${path[@]}")
path=("$temporary_dir/no path")
error_file="$temporary_dir/missing-helper-error"
if codex > /dev/null 2> "$error_file"; then
  print -u2 -- 'pisolino test failed: missing helper returned success'
  exit 1
else
  result_status=$?
fi
path=("${saved_path[@]}")
if (( result_status != 127 )) || ! command grep -q 'set PISOLINO_BIN or put pisolino on PATH' "$error_file"; then
  print -u2 -- 'pisolino test failed: missing helper error was unclear'
  exit 1
fi

(
  cd -- "${test_dir:h}"
  emulate -L zsh
  set +eu
  source scripts/prepare-shell.zsh > /dev/null
  if [[ "$options[errexit]" != off ]] || [[ "$options[unset]" != on ]]; then
    print -u2 -- 'pisolino test failed: prepare-shell changed caller shell options'
    exit 1
  fi
  if [[ "${commands[pisolino]:-}" != "${test_dir:h}/target/release/pisolino" ]]; then
    print -u2 -- 'pisolino test failed: prepare-shell did not prioritize the worktree binary'
    exit 1
  fi
) || exit 1

print -- 'pisolino plugin tests passed'
