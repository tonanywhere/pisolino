# Configuration

Settings apply when a supervised session starts. Nothing edits your shell or
agent configuration.

## Settings

`pisolino` reads `PISOLINO_MINUTES`, `PISOLINO_SHELLSAVER`, `PISOLINO_SCENE`
and `PISOLINO_SHELLSAVER_ROOT` itself, so they take effect for a direct
`pisolino -- codex` launch from any shell, and through either the Zsh or bash
plugin. A command-line flag wins over its variable, and an empty variable
counts as unset.

| Variable | Flag | Default | Meaning |
| --- | --- | --- | --- |
| `PISOLINO_MINUTES` | `--minutes N` | `15` | Idle duration in minutes; zero disables hibernation. Fractions work for testing. |
| `PISOLINO_SHELLSAVER` | `--shellsaver VALUE` | `true` | Use Shellsaver; `no`, `No`, `false`, `FALSE`, or `0` uses a static idle message. |
| `PISOLINO_SCENE` | `--scene NAME` | `aquarium` | `aquarium`, `logo`, `hermit`, or `party`. |
| `PISOLINO_SHELLSAVER_ROOT` | `--zsh-root DIR` | `$ZSH` when `PISOLINO_SHELLSAVER_ROOT` is unset or empty; none if both are unset | Oh My Zsh directory containing `tools/shellsaver.zsh`. |
| `PISOLINO_BIN` | | `pisolino` on `PATH` | Optional helper executable override, read by the shell plugins; see [architecture.md](architecture.md#shell-plugins). |
| `PISOLINO_DEBUG` | | Unset | Append state diagnostics to the named file (for example `/tmp/pisolino.log`). `1` or `0` prints to stderr only when stderr is not the client's terminal. An unopenable file disables diagnostics and warns only on a non-terminal stderr. Unset to disable. It has no flag; export it for the helper. |

An invalid `PISOLINO_MINUTES` or `PISOLINO_SCENE` fails with its variable name
in front of the same error as its flag, such as
`PISOLINO_SCENE: unknown Shellsaver scene`. `--help` and `--version` do not
read the variables.

Missing or failed Shellsaver falls back to the static idle message. Bash users
get that static message unless `zsh` is installed and
`PISOLINO_SHELLSAVER_ROOT` (or `ZSH`) points to an Oh My Zsh checkout with
`tools/shellsaver.zsh`.

## Shell plugins

Shell wrappers and the wrapper contract live under `shells/`; see
[architecture.md](architecture.md#shell-plugins).

## Set values for one launch

```zsh
PISOLINO_MINUTES=5 PISOLINO_SCENE=logo codex
```

```zsh
PISOLINO_DEBUG=/tmp/pisolino.log claude
```

```zsh
PISOLINO_MINUTES=30 PISOLINO_SHELLSAVER=false omp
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
omp --model @smol
```

```zsh
omp --continue
```
