# Troubleshooting

## A session never hibernates

Check, in order:

1. `PISOLINO_MINUTES` is greater than zero.
2. The session has a completed turn or an existing saved conversation.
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

The wrapper found no `pisolino` executable (exit status 127). Link the release
binary into a `PATH` directory:

```zsh
ln -sf /absolute/path/to/pisolino/target/release/pisolino ~/.local/bin/pisolino
```

Or point the wrapper at a build directly:

```zsh
PISOLINO_BIN=/absolute/path/to/pisolino codex
```

## `pisolino: helper is not executable: …`

`PISOLINO_BIN` or the `pisolino` on `PATH` exists but cannot be run. Rebuild the
release binary, or fix the link:

```zsh
cargo build --release && test -x target/release/pisolino
```

```zsh
ln -sf /absolute/path/to/pisolino/target/release/pisolino ~/.local/bin/pisolino
```

## The idle screen is blank instead of animated

Shellsaver could not be loaded, so Pisolino falls back to the static message.
Confirm the fallback deliberately:

```zsh
PISOLINO_SHELLSAVER=false codex
```

Then check the checkout:

```zsh
test -f "${PISOLINO_SHELLSAVER_ROOT:-$ZSH}/tools/shellsaver.zsh" && print -r -- found
```

Set `PISOLINO_SHELLSAVER_ROOT` if your Oh My Zsh checkout is elsewhere. Valid
scenes: `aquarium`, `logo`, `hermit`, `party`. See
[configuration.md](configuration.md).

## A new directory asks for folder trust

Answer the agent's own trust prompt. Pisolino does not change trust settings
and will not answer it for you.

## The terminal is left in a bad state

Pisolino restores the terminal on error cleanup. SIGKILL cannot run that
cleanup. Reset the terminal yourself:

```zsh
reset
```

## Ctrl-C ended the session instead of waking it

Ctrl-C on the idle screen exits the supervisor by design. To wake, press any
other key. For OMP and Claude, Ctrl-C on the idle screen also replaces the wake
message with the final `omp --resume ...` or `claude --resume ...` command.

## Text typed just before hibernation disappeared

Unsent text may be discarded when the client exits. Hibernation interrupts the
client; it does not wait for a draft.

## The client stays open during a background command

That is deliberate. If the background command's exit cannot be observed, the
supervisor keeps the client open rather than risking a lost session. See
[compatibility.md](compatibility.md#hibernation-blockers).
