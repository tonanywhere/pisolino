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

if (( $+commands[codex] )); then
  function codex() { _pisolino_run codex "$@"; }
fi

if (( $+commands[omp] )); then
  function omp() { _pisolino_run omp "$@"; }
fi

if (( $+commands[opencode] )); then
  function opencode() { _pisolino_run opencode "$@"; }
fi

if (( $+commands[pi] )); then
  function pi() { _pisolino_run pi "$@"; }
fi

if (( $+commands[claude] )); then
  function claude() { _pisolino_run claude "$@"; }
fi
