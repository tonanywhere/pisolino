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

if type -P codex >/dev/null 2>&1; then
  function codex {
    local binary
    binary="$(_pisolino_binary)" || return 127
    HERDR_AGENT=codex command "$binary" -- codex "$@"
  }
fi

if type -P omp >/dev/null 2>&1; then
  function omp {
    local binary
    binary="$(_pisolino_binary)" || return 127
    HERDR_AGENT=omp command "$binary" -- omp "$@"
  }
fi

if type -P opencode >/dev/null 2>&1; then
  function opencode {
    local binary
    binary="$(_pisolino_binary)" || return 127
    HERDR_AGENT=opencode command "$binary" -- opencode "$@"
  }
fi

if type -P pi >/dev/null 2>&1; then
  function pi {
    local binary
    binary="$(_pisolino_binary)" || return 127
    HERDR_AGENT=pi command "$binary" -- pi "$@"
  }
fi

if type -P claude >/dev/null 2>&1; then
  function claude {
    local binary
    binary="$(_pisolino_binary)" || return 127
    HERDR_AGENT=claude command "$binary" -- claude "$@"
  }
fi
