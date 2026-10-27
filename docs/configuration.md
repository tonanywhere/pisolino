# Configuration

Settings apply when a supervised session starts. Nothing edits your shell or
agent configuration.

## Settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `PISOLINO_MINUTES` | `15` | Idle duration in minutes; zero disables hibernation. Fractions work for testing. |
| `PISOLINO_SHELLSAVER` | `true` | Use Shellsaver; `no`, `No`, `false`, `FALSE`, or `0` uses a static idle message. |
| `PISOLINO_SCENE` | `aquarium` | `aquarium`, `logo`, `hermit`, or `party`. |
| `PISOLINO_SHELLSAVER_ROOT` | `$ZSH` | Oh My Zsh directory containing `tools/shellsaver.zsh`. |
| `PISOLINO_BIN` | `pisolino` on `PATH` | Optional helper executable override. |
| `PISOLINO_DEBUG` | Unset | Append state diagnostics to the named file (for example `/tmp/pisolino.log`). `1` or `0` prints to stderr only when stderr is not the client's terminal. An unopenable file disables diagnostics and warns only on a non-terminal stderr. Unset to disable. Export it for the helper. |

Missing or failed Shellsaver falls back to the static idle message.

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
