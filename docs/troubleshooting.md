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
the static message. Run `pisolino shellsaver list` to see what the chosen one
needs; requirements and fixes are in [shellsavers.md](shellsavers.md).

## The animation keeps running while the terminal is not focused

`rmatrix` and `cmatrix` pause from focus reports. Some terminals send them
only when focus changes, and some never send them. Inside tmux, add
`set -g focus-events on` to `~/.tmux.conf`. The config file can also turn the
pause off with `pause_when_unfocused = false`; see
[configuration.md](configuration.md#settings) and
[shellsavers.md](shellsavers.md#pauses-when-you-look-away).

## `pisolino: <path>: pause_when_unfocused must be true or false`

The config file holds a value that is not a TOML boolean. Set it to `true` or
`false`, or remove the key to use the default `true`; see
[configuration.md](configuration.md#settings) for when the file is read.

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
wake key your shellsaver accepts: with `static`, `cmatrix`, or `rmatrix`, Enter
or a printable key; the Oh My Zsh scenes wake on any key. See
[usage.md](usage.md#wake-a-hibernated-session) for the exact keys. Resizes and
tab switches never wake. For OMP, Pi, Claude, and OpenCode, Ctrl-C on the idle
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
