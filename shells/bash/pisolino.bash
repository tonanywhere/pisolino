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

function _pisolino_run {
  local agent="$1" binary
  shift
  binary="$(_pisolino_binary)" || return 127
  if [ "${HERDR_ENV:-}" = 1 ]; then
    local -x HERDR_AGENT="$agent"
  fi
  command "$binary" -- "$agent" "$@"
}

if type -P codex >/dev/null 2>&1; then
  function codex { _pisolino_run codex "$@"; }
fi

if type -P omp >/dev/null 2>&1; then
  function omp { _pisolino_run omp "$@"; }
fi

if type -P opencode >/dev/null 2>&1; then
  function opencode { _pisolino_run opencode "$@"; }
fi

if type -P pi >/dev/null 2>&1; then
  function pi { _pisolino_run pi "$@"; }
fi

if type -P claude >/dev/null 2>&1; then
  function claude { _pisolino_run claude "$@"; }
fi
