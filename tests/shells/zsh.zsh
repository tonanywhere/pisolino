#!/usr/bin/env zsh

if [[ ${PISOLINO_TEST_STUB-} == 1 ]]; then
  if [[ ${1-} != -- ]]; then
    print -u2 -- "pisolino test failed: helper must be called as -- <agent> <args…>: $*"
    exit 1
  fi
  printf '%s\0' "$@" > "$PISOLINO_TEST_RECORD"
  print -rn -- "${HERDR_AGENT-<unset>}" > "$PISOLINO_TEST_AGENT"
  printf '%s\0' \
    "${PISOLINO_MINUTES-<unset>}" \
    "${PISOLINO_SHELLSAVER-<unset>}" \
    "${PISOLINO_SHELLSAVER_ROOT-<unset>}" \
    "${ZSH-<unset>}" > "$PISOLINO_TEST_ENV"
  exit 0
fi

set -eu

test_dir="${0:A:h}"
plugin="${test_dir:h:h}/shells/zsh/pisolino.plugin.zsh"
temporary_dir="$(mktemp -d)"
trap 'command rm -rf -- "$temporary_dir"' EXIT

export PISOLINO_TEST_RECORD="$temporary_dir/actual"
export PISOLINO_TEST_AGENT="$temporary_dir/agent"
export PISOLINO_TEST_ENV="$temporary_dir/env"
export PISOLINO_TEST_STUB=1
unset HERDR_ENV HERDR_AGENT PISOLINO_DISABLED_AGENTS
export PISOLINO_BIN="$0"
export ZSH="$temporary_dir/zsh root"
export PISOLINO_MINUTES='7 minutes'
export PISOLINO_SHELLSAVER=static

agents_bin="$temporary_dir/agents-bin"
command mkdir -p "$agents_bin"
for agent in codex omp claude pi opencode; do
  printf '#!/bin/sh\n' > "$agents_bin/$agent"
  command chmod 755 "$agents_bin/$agent"
done
export PATH="$agents_bin:$PATH"

release_binary="${test_dir:h:h}/target/release/pisolino"
if [[ ! -x "$release_binary" ]]; then
  print -u2 -- "pisolino test failed: build the release binary first: $release_binary"
  exit 1
fi

eval_error="$temporary_dir/eval-error"
(
  cd -- "$temporary_dir"
  env -u PISOLINO_BIN -u PISOLINO_TEST_STUB -u PISOLINO_DISABLED_AGENTS \
    -u HERDR_ENV -u HERDR_AGENT -u PISOLINO_SHELLSAVER_ROOT \
    PATH="$agents_bin:$PATH" ZSH="$temporary_dir/zsh root" \
    zsh -f -d -c '
      set -eu
      wrapper="$("$1" init zsh 2> "$2")"
      eval "$wrapper" 2>> "$2"
      wrapper="$("$1" init zsh 2>> "$2")"
      eval "$wrapper" 2>> "$2"
      for agent in codex omp claude pi opencode; do
        (( ${+functions[$agent]} )) ||
          { print -u2 -- "eval did not define $agent"; exit 1; }
      done
      if [[ -s "$2" ]]; then
        print -u2 -- "eval printed to stderr"
        exit 1
      fi
      [[ "${PISOLINO_SHELLSAVER_ROOT-}" == "$ZSH" ]] ||
        { print -u2 -- "eval did not export PISOLINO_SHELLSAVER_ROOT from ZSH"; exit 1; }
      [[ "${(t)PISOLINO_SHELLSAVER_ROOT}" == *export* ]] ||
        { print -u2 -- "PISOLINO_SHELLSAVER_ROOT is not exported"; exit 1; }
    ' _ "$release_binary" "$eval_error"
) || {
  if [[ -s "$eval_error" ]]; then
    print -u2 -- "pisolino test failed: $(<"$eval_error")"
  fi
  exit 1
}

unset PISOLINO_SHELLSAVER_ROOT
source "$plugin"
if [[ "${PISOLINO_SHELLSAVER_ROOT-}" != "$ZSH" ]]; then
  print -u2 -- 'plugin did not export PISOLINO_SHELLSAVER_ROOT from ZSH'
  exit 1
fi

export PISOLINO_SHELLSAVER_ROOT="$temporary_dir/shellsaver root"
source "$plugin"
if [[ "$PISOLINO_SHELLSAVER_ROOT" != "$temporary_dir/shellsaver root" ]]; then
  print -u2 -- 'plugin replaced an explicit PISOLINO_SHELLSAVER_ROOT'
  exit 1
fi

hostile_args=(--model 'value with spaces' 'quoted "value"' 'literal $HOME' '`tick`' '' '--version')
for herdr_env in 1 unset; do
  if [[ "$herdr_env" == 1 ]]; then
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
    if [[ "$herdr_env" == 1 && "${HERDR_ENV-}" != 1 ]]; then
      print -u2 -- "pisolino test failed: $agent changed HERDR_ENV in the caller shell"
      exit 1
    fi

    printf '%s\0' -- "$agent" "${hostile_args[@]}" > "$temporary_dir/$agent-$herdr_env-expected"
    if ! command cmp -s "$temporary_dir/$agent-$herdr_env-expected" "$PISOLINO_TEST_RECORD"; then
      print -u2 -- "pisolino test failed: $agent helper arguments did not match (HERDR_ENV=$herdr_env)"
      exit 1
    fi

    if [[ "$herdr_env" == 1 ]]; then
      expected_hint="$agent"
    else
      expected_hint='<unset>'
    fi
    agent_hint="$(<"$PISOLINO_TEST_AGENT")"
    if [[ "$agent_hint" != "$expected_hint" ]]; then
      print -u2 -- "pisolino test failed: $agent Herdr agent hint was $agent_hint (HERDR_ENV=$herdr_env)"
      exit 1
    fi

    printf '%s\0' "$PISOLINO_MINUTES" "$PISOLINO_SHELLSAVER" \
      "$PISOLINO_SHELLSAVER_ROOT" "$ZSH" > "$temporary_dir/$agent-$herdr_env-expected-env"
    if ! command cmp -s "$temporary_dir/$agent-$herdr_env-expected-env" "$PISOLINO_TEST_ENV"; then
      print -u2 -- "pisolino test failed: $agent environment did not reach the helper (HERDR_ENV=$herdr_env)"
      exit 1
    fi
  done
done

if (( ${+HERDR_AGENT} )); then
  print -u2 -- 'pisolino test failed: HERDR_AGENT leaked into the caller shell'
  exit 1
fi
if (( ${+HERDR_ENV} )); then
  print -u2 -- 'pisolino test failed: HERDR_ENV leaked into the caller shell'
  exit 1
fi

export PISOLINO_TEST_RECORD="$temporary_dir/gate-actual"
export PISOLINO_TEST_AGENT="$temporary_dir/gate-agent"
export PISOLINO_TEST_ENV="$temporary_dir/gate-env"

function check_hint() {
  local expected="$1" label="$2" actual
  command rm -f -- "$PISOLINO_TEST_RECORD" "$PISOLINO_TEST_AGENT" "$PISOLINO_TEST_ENV"
  codex --version
  actual="$(<"$PISOLINO_TEST_AGENT")"
  if [[ "$actual" != "$expected" ]]; then
    print -u2 -- "pisolino test failed: $label hint was $actual"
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
unfunction check_hint

path_dir="$temporary_dir/bin"
command mkdir -p "$path_dir"
command ln -s "${0:A}" "$path_dir/pisolino"
export PATH="$path_dir:$PATH"
unset PISOLINO_BIN
export HERDR_ENV=1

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
unset HERDR_ENV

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

export PISOLINO_BIN="$temporary_dir/not executable"
: > "$PISOLINO_BIN"
error_file="$temporary_dir/not-executable-error"
if codex > /dev/null 2> "$error_file"; then
  print -u2 -- 'pisolino test failed: non-executable helper returned success'
  exit 1
else
  result_status=$?
fi
if (( result_status != 127 )) || ! command grep -q 'helper is not executable' "$error_file"; then
  print -u2 -- 'pisolino test failed: non-executable helper error was unclear'
  exit 1
fi

release_binary="${test_dir:h:h}/target/release/pisolino"
fixture_dir="$temporary_dir/codex-bin"
command mkdir -p "$fixture_dir"
command ln -s "${test_dir:h:h}/tests/fake-bin/codex-0.166.0" "$fixture_dir/codex"
codex_started="$temporary_dir/codex-started"
error_file="$temporary_dir/shellsaver-error"
result_status=0
(
  unset PISOLINO_MINUTES PISOLINO_SHELLSAVER_ROOT ZSH HERDR_ENV
  export PISOLINO_BIN="$release_binary"
  export FAKE_RECORD_ARGS="$codex_started"
  export PATH="$fixture_dir:$PATH"
  PISOLINO_SHELLSAVER=nope codex > /dev/null 2> "$error_file"
) || result_status=$?
if (( result_status != 2 )); then
  print -u2 -- "pisolino test failed: invalid PISOLINO_SHELLSAVER exited with $result_status"
  exit 1
fi
if ! command grep -q 'PISOLINO_SHELLSAVER: unknown shellsaver' "$error_file"; then
  print -u2 -- 'pisolino test failed: invalid PISOLINO_SHELLSAVER did not name the variable'
  exit 1
fi
if [[ -e "$codex_started" ]]; then
  print -u2 -- 'pisolino test failed: invalid PISOLINO_SHELLSAVER started the client'
  exit 1
fi

(
  cd -- "${test_dir:h:h}"
  emulate -L zsh
  set +eu
  source scripts/prepare-shell.zsh > /dev/null
  if [[ "$options[errexit]" != off ]] || [[ "$options[unset]" != on ]]; then
    print -u2 -- 'pisolino test failed: prepare-shell changed caller shell options'
    exit 1
  fi
  if [[ "${commands[pisolino]:-}" != "${test_dir:h:h}/target/release/pisolino" ]]; then
    print -u2 -- 'pisolino test failed: prepare-shell did not prioritize the worktree binary'
    exit 1
  fi
) || exit 1

only_codex_bin="$temporary_dir/only-codex-bin"
command mkdir -p "$only_codex_bin"
printf '#!/bin/sh\n' > "$only_codex_bin/codex"
command chmod 755 "$only_codex_bin/codex"
(
  PATH="$only_codex_bin"
  unfunction codex omp claude pi opencode
  rehash
  source "$plugin"
  if (( ! ${+functions[codex]} )); then
    print -u2 -- 'pisolino test failed: installed agent codex was not wrapped'
    exit 1
  fi
  for missing in omp claude pi opencode; do
    if (( ${+functions[$missing]} )); then
      print -u2 -- "pisolino test failed: uninstalled agent $missing was wrapped"
      exit 1
    fi
  done
) || exit 1

function check_functions() {
  local label="$1" error_file="$2" agent
  shift 2
  local -a unwrapped=("$@")
  if [[ -s "$error_file" ]]; then
    print -u2 -- "pisolino test failed: $label printed to stderr: $(<"$error_file")"
    exit 1
  fi
  for agent in codex omp claude pi opencode; do
    if (( ${unwrapped[(Ie)$agent]} )); then
      if (( ${+functions[$agent]} )); then
        print -u2 -- "pisolino test failed: $label left $agent wrapped"
        exit 1
      fi
    elif (( ! ${+functions[$agent]} )); then
      print -u2 -- "pisolino test failed: $label did not wrap $agent"
      exit 1
    elif [[ "${functions[$agent]}" != *"_pisolino_run $agent "* ]]; then
      print -u2 -- "pisolino test failed: $label wired $agent to the wrong launcher"
      exit 1
    fi
  done
}

error_file="$temporary_dir/disabled-list-error"
(
  unfunction codex omp claude pi opencode
  rehash
  set -eu
  export PISOLINO_DISABLED_AGENTS='codex omp'
  source "$plugin" 2> "$error_file"
  check_functions 'a codex omp list' "$error_file" codex omp
) || exit 1

error_file="$temporary_dir/disabled-ifs-error"
(
  unfunction codex omp claude pi opencode
  rehash
  IFS=,
  export PISOLINO_DISABLED_AGENTS=$'codex\tcodex\nomp'
  source "$plugin" 2> "$error_file"
  check_functions 'a tab, newline, and repeat list with hostile IFS' "$error_file" codex omp
) || exit 1

error_file="$temporary_dir/disabled-glob-error"
(
  unfunction codex omp claude pi opencode
  rehash
  setopt globsubst
  cd -- "$temporary_dir"
  : > codex
  : > omp
  export PISOLINO_DISABLED_AGENTS='foo * codex'
  source "$plugin" 2> "$error_file"
  check_functions 'unknown and glob-like names' "$error_file" codex
) || exit 1

error_file="$temporary_dir/disabled-resource-error"
(
  unfunction codex omp claude pi opencode
  rehash
  source "$plugin" 2> "$error_file"
  check_functions 'a first load' "$error_file"
  export PISOLINO_DISABLED_AGENTS=codex
  source "$plugin" 2> "$error_file"
  check_functions 'a re-source with codex listed' "$error_file" codex
) || exit 1

error_file="$temporary_dir/disabled-user-function-error"
(
  unfunction codex omp claude pi opencode
  rehash
  function codex() { print -r -- user-codex }
  function codex-full() { _pisolino_run codex --full-auto "$@" }
  user_body="${functions[codex]}"
  full_body="${functions[codex-full]}"
  export PISOLINO_DISABLED_AGENTS='codex-full codex'
  source "$plugin" 2> "$error_file"
  if [[ "${functions[codex]-}" != "$user_body" ]]; then
    print -u2 -- 'pisolino test failed: a user codex function was replaced or removed'
    exit 1
  fi
  if [[ "${functions[codex-full]-}" != "$full_body" ]]; then
    print -u2 -- 'pisolino test failed: an unknown listed name removed its user function'
    exit 1
  fi
  for wrapped in omp claude pi opencode; do
    if [[ "${functions[$wrapped]-}" != *"_pisolino_run $wrapped "* ]]; then
      print -u2 -- "pisolino test failed: a user function with codex listed did not wrap $wrapped"
      exit 1
    fi
  done
) || exit 1

error_file="$temporary_dir/disabled-dash-name-error"
(
  unfunction codex omp claude pi opencode
  rehash
  set -eu
  function -m() { _pisolino_run x }
  dash_body="${functions[-m]}"
  export PISOLINO_DISABLED_AGENTS='-m'
  source "$plugin" 2> "$error_file"
  check_functions 'a dash-prefixed name' "$error_file"
  if [[ "${functions[-m]-}" != "$dash_body" ]]; then
    print -u2 -- 'pisolino test failed: a dash-prefixed user function was removed'
    exit 1
  fi
) || exit 1

error_file="$temporary_dir/disabled-missing-agent-error"
empty_bin="$temporary_dir/empty-bin"
command mkdir -p "$empty_bin"
(
  unfunction codex omp claude pi opencode
  PATH="$empty_bin"
  rehash
  set -eu
  function codex() { _pisolino_run codex "$@" }
  export PISOLINO_DISABLED_AGENTS=codex
  source "$plugin" 2> "$error_file"
  if [[ -s "$error_file" ]]; then
    print -u2 -- "pisolino test failed: a listed agent off PATH printed to stderr: $(<"$error_file")"
    exit 1
  fi
  if (( ${+functions[codex]} )); then
    print -u2 -- 'pisolino test failed: a listed agent off PATH kept its wrapper'
    exit 1
  fi
) || exit 1

error_file="$temporary_dir/disabled-unset-error"
(
  unfunction codex omp claude pi opencode
  rehash
  unset PISOLINO_DISABLED_AGENTS
  source "$plugin" 2> "$error_file"
  check_functions 'an unset list' "$error_file"
) || exit 1

error_file="$temporary_dir/disabled-empty-error"
(
  unfunction codex omp claude pi opencode
  rehash
  export PISOLINO_DISABLED_AGENTS=
  source "$plugin" 2> "$error_file"
  check_functions 'an empty list' "$error_file"
) || exit 1

error_file="$temporary_dir/disabled-value-error"
(
  unfunction codex omp claude pi opencode
  rehash
  setopt warn_create_global
  PISOLINO_DISABLED_AGENTS='codex omp'
  source "$plugin" 2> "$error_file"
  check_functions 'a plain assignment' "$error_file" codex omp
  if [[ "$PISOLINO_DISABLED_AGENTS" != 'codex omp' ]]; then
    print -u2 -- 'pisolino test failed: sourcing changed PISOLINO_DISABLED_AGENTS'
    exit 1
  fi
  if [[ "${(t)PISOLINO_DISABLED_AGENTS}" == *export* ]]; then
    print -u2 -- 'pisolino test failed: sourcing exported PISOLINO_DISABLED_AGENTS'
    exit 1
  fi
) || exit 1
unfunction check_functions

print -- 'pisolino plugin tests passed'
