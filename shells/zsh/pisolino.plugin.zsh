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

function codex() {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=codex command "$binary" -- codex "$@"
}

function omp() {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=omp command "$binary" -- omp "$@"
}

function opencode() {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=opencode command "$binary" -- opencode "$@"
}

function pi() {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=pi command "$binary" -- pi "$@"
}

function claude() {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=claude command "$binary" -- claude "$@"
}
