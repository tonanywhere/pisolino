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

  local -a arguments
  arguments=(--minutes "${PISOLINO_MINUTES:-15}" --shellsaver "${PISOLINO_SHELLSAVER:-true}" --scene "${PISOLINO_SCENE:-aquarium}")
  local shellsaver_root="${PISOLINO_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=codex command "$binary" "${arguments[@]}" -- codex "$@"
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

  local -a arguments
  arguments=(--minutes "${PISOLINO_MINUTES:-15}" --shellsaver "${PISOLINO_SHELLSAVER:-true}" --scene "${PISOLINO_SCENE:-aquarium}")
  local shellsaver_root="${PISOLINO_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=omp command "$binary" "${arguments[@]}" -- omp "$@"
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

  local -a arguments
  arguments=(--minutes "${PISOLINO_MINUTES:-15}" --shellsaver "${PISOLINO_SHELLSAVER:-true}" --scene "${PISOLINO_SCENE:-aquarium}")
  local shellsaver_root="${PISOLINO_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=opencode command "$binary" "${arguments[@]}" -- opencode "$@"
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

  local -a arguments
  arguments=(--minutes "${PISOLINO_MINUTES:-15}" --shellsaver "${PISOLINO_SHELLSAVER:-true}" --scene "${PISOLINO_SCENE:-aquarium}")
  local shellsaver_root="${PISOLINO_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=pi command "$binary" "${arguments[@]}" -- pi "$@"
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

  local -a arguments
  arguments=(--minutes "${PISOLINO_MINUTES:-15}" --shellsaver "${PISOLINO_SHELLSAVER:-true}" --scene "${PISOLINO_SCENE:-aquarium}")
  local shellsaver_root="${PISOLINO_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=claude command "$binary" "${arguments[@]}" -- claude "$@"
}
