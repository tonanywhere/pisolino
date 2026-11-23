# Usage: link this repo to $ZSH_CUSTOM/plugins/pisolino, then add `pisolino` to
# plugins=(...) in ~/.zshrc (docs/install.md). For local development, set
# PISOLINO_BIN and source this file directly.

function codex() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi

  HERDR_AGENT=codex command "$binary" -- codex "$@"
}

function omp() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi

  HERDR_AGENT=omp command "$binary" -- omp "$@"
}

function opencode() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi

  HERDR_AGENT=opencode command "$binary" -- opencode "$@"
}

function pi() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi

  HERDR_AGENT=pi command "$binary" -- pi "$@"
}

function claude() {
  local binary="${PISOLINO_BIN:-${commands[pisolino]:-}}"
  if [[ -z "$binary" ]]; then
    print -u2 -- 'pisolino: set PISOLINO_BIN or put pisolino on PATH'
    return 127
  fi
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is not executable: $binary"
    return 127
  fi

  HERDR_AGENT=claude command "$binary" -- claude "$@"
}
