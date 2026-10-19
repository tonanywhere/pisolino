typeset -g _PISOLINO_PLUGIN_DIR="${${(%):-%N}:A:h}"

function codex() {
  local binary="${PISOLINO_BIN:-${_PISOLINO_PLUGIN_DIR}/target/release/pisolino}"
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is missing or not executable: $binary"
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
  local binary="${PISOLINO_BIN:-${_PISOLINO_PLUGIN_DIR}/target/release/pisolino}"
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "pisolino: helper is missing or not executable: $binary"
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
