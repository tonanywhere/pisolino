# Configuration

Settings apply when a supervisor run starts. Nothing edits your shell or
agent configuration.

## Settings

`pisolino` reads `PISOLINO_MINUTES`, `PISOLINO_SHELLSAVER` and
`PISOLINO_SHELLSAVER_ROOT` itself, so they take effect when you call
`pisolino -- codex` yourself from any shell, and through either the Zsh or bash
shell wrapper. The shell wrappers also read `PISOLINO_DISABLED_AGENTS`; the
binary never does. A command-line flag wins over its variable, and an empty
variable counts as unset.

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `PISOLINO_MINUTES` | `--minutes N` | `15` | Idle duration in minutes; zero disables hibernation. Fractions work for testing. |
| `PISOLINO_SHELLSAVER` | `--shellsaver NAME` | `static`, unless changed with `pisolino shellsaver set NAME` | Idle screen shellsaver: `static`, `aquarium`, `logo`, `hermit`, `party`, or `cmatrix`. `static` prints the plain idle message. |
| `PISOLINO_SHELLSAVER_ROOT` | `--zsh-root DIR` | `$ZSH` when `PISOLINO_SHELLSAVER_ROOT` is unset or empty; none if both are unset | Oh My Zsh directory containing `tools/shellsaver.zsh`; used by the `aquarium`, `logo`, `hermit`, and `party` shellsavers. |
| `PISOLINO_BIN` | | `pisolino` on `PATH` | Optional helper executable override, read by the shell wrappers; see [architecture.md](architecture.md#shell-wrappers). |
| `PISOLINO_DISABLED_AGENTS` | | Unset | Agents that get no wrapper, separated by spaces, tabs, or newlines: `codex`, `omp`, `claude`, `pi`, `opencode`. Matching is exact and case-sensitive; unknown names are ignored silently. Read by the Zsh and bash shell wrappers at load, so a new shell or a re-source applies it; at load it also removes a listed agent's pisolino wrapper, identified by a body that calls `_pisolino_run`. Check the effect with `type <agent>`: a shell function is supervised, a binary path is not. |
| `PISOLINO_DEBUG` | | Unset | Append state diagnostics to the named file (for example `/tmp/pisolino.log`). `1` or `0` prints to stderr only when stderr is not the client's terminal. An unopenable file disables diagnostics and warns only on a non-terminal stderr. Unset to disable. It has no flag; export it for the helper. |

The shellsaver choice also comes from `~/.config/pisolino/config.toml`, with
the key `shellsaver = "<name>"`. `~` comes from `HOME`; `XDG_CONFIG_HOME` is
not read. A missing or empty file is fine. The precedence is the flag, then
`PISOLINO_SHELLSAVER`, then the file value, then `static`. An invalid value,
or a file that cannot be read or parsed, fails with the file path in front of
the error. Save a choice without editing shell files:

```zsh
pisolino shellsaver set cmatrix
```

That creates `~/.config/pisolino/` when needed, writes the `shellsaver` key,
and leaves other keys alone. An unknown name fails and leaves the file
unchanged. A shell that exports `PISOLINO_SHELLSAVER` still overrides the saved
choice for that shell.

An invalid `PISOLINO_MINUTES` or `PISOLINO_SHELLSAVER` fails with its variable
name in front of the same error as its flag, such as
`PISOLINO_SHELLSAVER: unknown shellsaver`. `pisolino shellsaver list` warns
instead of failing when the selected name from the variable or the config file
is invalid. `--help` and `--version` do not read the variables or the config
file. Any old boolean-ish value is rejected: use
`static` instead of `false`, `no`, `No`, `FALSE`, or `0`, and a scene name or
`cmatrix` instead of `true`, `yes`, or `1`.

The `aquarium`, `logo`, `hermit`, and `party` shellsavers need `zsh` and an Oh
My Zsh checkout with `tools/shellsaver.zsh`. `cmatrix` needs its program on
`PATH`. pisolino resolves the choice once at launch: if the chosen shellsaver
is not ready, it prints the reason at launch and uses the static idle message
instead of failing. A shellsaver that exits without waking the session also
falls back to the static idle message, which names the cause. The Zsh shell
wrapper exports `PISOLINO_SHELLSAVER_ROOT` from `$ZSH` when that variable is
unset, so an interactive Oh My Zsh shell finds its checkout without exporting
`ZSH`. To check readiness and try a shellsaver without a session, see
[usage.md](usage.md#try-shellsavers).

## Shell wrappers

Shell wrappers and the wrapper contract live under `shells/`; the binary
prints them with `pisolino init bash|zsh`, and the wrapper contract is in
[architecture.md](architecture.md#shell-wrappers).

## Set values for one launch

```zsh
PISOLINO_MINUTES=5 PISOLINO_SHELLSAVER=logo codex
```

```zsh
PISOLINO_DEBUG=/tmp/pisolino.log claude
```

```zsh
PISOLINO_MINUTES=30 PISOLINO_SHELLSAVER=cmatrix omp
```

## Set values for the rest of the shell

```zsh
export PISOLINO_MINUTES=30 PISOLINO_SHELLSAVER_ROOT="$HOME/ohmyzsh"
codex
```

Reset diagnostics:

```zsh
unset PISOLINO_DEBUG
```

## Codex examples

```zsh
codex -m gpt-5.6-luna
```

```zsh
codex -C /path/to/project
```

## OMP examples

```zsh
omp --model=@smol
```

```zsh
omp --continue
```
