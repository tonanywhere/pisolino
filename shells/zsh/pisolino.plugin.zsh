# Usage: link this repo to $ZSH_CUSTOM/plugins/pisolino, then add `pisolino` to
# plugins=(...) in ~/.zshrc (docs/install.md). For local development, set
# PISOLINO_BIN and source the root pisolino.plugin.zsh directly.

if [[ -z "${PISOLINO_SHELLSAVER_ROOT-}" && -n "${ZSH-}" ]]; then
  export PISOLINO_SHELLSAVER_ROOT="$ZSH"
fi

function _pisolino_binary() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi
  print -r -- "$binary"
}

function _pisolino_run() {
  local agent="$1" binary
  shift
  binary="$(_pisolino_binary)" || return 127
  if [[ "${HERDR_ENV:-}" == 1 ]]; then
    local -x HERDR_AGENT="$agent"
  fi
  command "$binary" -- "$agent" "$@"
}

function _pisolino_disabled_agents() {
  local IFS=$' \t\n' value="${PISOLINO_DISABLED_AGENTS-}" name
  setopt local_options no_glob
  for name in ${=value}; do
    print -r -- "$name"
  done
}

function _pisolino_disabled() {
  local agent="$1" name
  setopt local_options no_glob
  for name in ${(f)"$(_pisolino_disabled_agents)"}; do
    if [[ "$name" == "$agent" ]]; then
      return 0
    fi
  done
  return 1
}

function _pisolino_drop_stale_wrappers() {
  local agent
  for agent in codex omp claude pi opencode; do
    if _pisolino_disabled "$agent" && (( ${+functions[$agent]} )) && [[ "${functions[$agent]-}" == *_pisolino_run* ]]; then
      unfunction -- "$agent"
    fi
  done
}
_pisolino_drop_stale_wrappers
unfunction _pisolino_drop_stale_wrappers

if (( $+commands[codex] )) && ! _pisolino_disabled codex; then
  function codex() { _pisolino_run codex "$@"; }
fi

if (( $+commands[omp] )) && ! _pisolino_disabled omp; then
  function omp() { _pisolino_run omp "$@"; }
fi

if (( $+commands[opencode] )) && ! _pisolino_disabled opencode; then
  function opencode() { _pisolino_run opencode "$@"; }
fi

if (( $+commands[pi] )) && ! _pisolino_disabled pi; then
  function pi() { _pisolino_run pi "$@"; }
fi

if (( $+commands[claude] )) && ! _pisolino_disabled claude; then
  function claude() { _pisolino_run claude "$@"; }
fi
