# Troubleshooting

## A session never hibernates

Check, in order:

1. `PISOLINO_MINUTES` is greater than zero.
2. The client has completed a turn, or its session already has saved history.
3. Nothing in [hibernation blockers](compatibility.md#hibernation-blockers) is
   active.

Turn on diagnostics for one launch:

```zsh
PISOLINO_DEBUG=/tmp/pisolino.log codex
```

Diagnostics append state transitions to that file. An interactive agent owns
the terminal, so writing them there would corrupt its fullscreen TUI; `1` or `0`
instead prints to stderr only when stderr is redirected away from the terminal.
Unset the variable to disable:

```zsh
unset PISOLINO_DEBUG
```

## `pisolino: set PISOLINO_BIN or put pisolino on PATH`

The wrapper found no `pisolino` executable (exit status 127). Rerun the
[install](install.md), and make sure its binary directory (`~/.local/bin` from
the install script, `~/.cargo/bin` from a Cargo install, or the directory you
set with `PISOLINO_BIN_DIR` at install time) is on `PATH`.

Or point the wrapper at a build with `PISOLINO_BIN`:

```zsh
PISOLINO_BIN=/absolute/path/to/pisolino codex
```

## `pisolino: helper is not executable: …`

`PISOLINO_BIN` or the `pisolino` on `PATH` exists but cannot be run. Rerun the
[install](install.md), and remove any stale link that shadows it.

## The idle screen is plain instead of animated

The chosen shellsaver was not ready or exited without waking, so pisolino uses
the static message. When the shellsaver is not ready, pisolino prints the reason
at startup; when it exits without waking, the fallback message names the cause.
Force the plain idle screen deliberately:

```zsh
PISOLINO_SHELLSAVER=static codex
```

Choose `cmatrix` for its rain, or an Oh My Zsh scene:

```zsh
PISOLINO_SHELLSAVER=cmatrix codex
PISOLINO_SHELLSAVER=aquarium codex
```

`cmatrix` needs its program on `PATH`. The `aquarium`, `logo`, `hermit`, and
`party` scenes need `zsh` and an Oh My Zsh checkout. Check the checkout:

```zsh
test -f "${PISOLINO_SHELLSAVER_ROOT:-$ZSH}/tools/shellsaver.zsh" && print -r -- found
```

Set `PISOLINO_SHELLSAVER_ROOT` if your Oh My Zsh checkout is elsewhere. See
[configuration.md](configuration.md).

## A new directory asks for folder trust

Answer the agent's own trust prompt. Pisolino does not change trust settings
and will not answer it for you.

## The terminal is left in a bad state

Pisolino restores the terminal when an error ends the supervisor. SIGKILL
cannot run terminal restoration. Reset the terminal yourself:

```zsh
reset
```

## Ctrl-C ended the supervisor instead of waking it

Ctrl-C on the idle screen exits the supervisor by design. To wake, press the
wake key your shellsaver accepts: with `static` or `cmatrix`, Enter or a
printable key; the Oh My Zsh scenes wake on any key. See
[usage.md](usage.md#wake-a-hibernated-session) for the exact keys. Resizes and
tab switches never wake. For OMP, pi, Claude, and opencode, Ctrl-C on the idle
screen also replaces the wake message with the final `omp --resume ...`,
`pi '--session' ...`, `claude --resume ...`, or
`opencode '<cwd>' '--session' ...` command.

## Text typed just before hibernation disappeared

Unsent text may be discarded when the client exits. Hibernation sends a
shutdown request; it does not wait for a draft.

## The client stays open during a background command

That is deliberate. If the background command's exit cannot be observed, the
supervisor keeps the client open rather than risking a lost session. See
[compatibility.md](compatibility.md#hibernation-blockers).
