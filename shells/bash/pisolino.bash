# Usage: source this file from ~/.bashrc (docs/install.md). For local
# development, set PISOLINO_BIN and source it directly.

function _pisolino_binary {
  local binary="${PISOLINO_BIN:-}"
  if [ -z "$binary" ]; then
    binary="$(type -P pisolino || true)"
  fi
  if [ -z "$binary" ]; then
    printf '%s\n' 'pisolino: set PISOLINO_BIN or put pisolino on PATH' >&2
    return 127
  fi
  if [ ! -x "$binary" ]; then
    printf 'pisolino: helper is not executable: %s\n' "$binary" >&2
    return 127
  fi
  printf '%s\n' "$binary"
}

function codex {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=codex command "$binary" -- codex "$@"
}

function omp {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=omp command "$binary" -- omp "$@"
}

function opencode {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=opencode command "$binary" -- opencode "$@"
}

function pi {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=pi command "$binary" -- pi "$@"
}

function claude {
  local binary
  binary="$(_pisolino_binary)" || return 127
  HERDR_AGENT=claude command "$binary" -- claude "$@"
}
