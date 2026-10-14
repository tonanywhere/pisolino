typeset -g _AGENT_IDLE_PLUGIN_DIR="${${(%):-%N}:A:h}"

function codex() {
  local binary="${AGENT_IDLE_BIN:-${_AGENT_IDLE_PLUGIN_DIR}/target/release/agent-idle}"
  if [[ ! -x "$binary" ]]; then
    print -u2 -- "agent-idle: helper is missing or not executable: $binary"
    return 127
  fi

  local -a arguments
  arguments=(--minutes "${AGENT_IDLE_MINUTES:-15}" --shellsaver "${AGENT_IDLE_SHELLSAVER:-true}" --scene "${AGENT_IDLE_SCENE:-aquarium}")
  local shellsaver_root="${AGENT_IDLE_SHELLSAVER_ROOT:-${ZSH:-}}"
  if [[ -n "$shellsaver_root" ]]; then
    arguments+=(--zsh-root "$shellsaver_root")
  fi

  HERDR_AGENT=codex command "$binary" "${arguments[@]}" -- codex "$@"
}
