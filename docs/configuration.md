# Configuration

Settings apply when a supervised session starts. Nothing edits your shell or
Codex/OMP configuration.

## Settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `PISOLINO_MINUTES` | `15` | Idle duration in minutes; zero disables hibernation. Fractions work for testing. |
| `PISOLINO_SHELLSAVER` | `true` | Use Shellsaver; `no`, `No`, `false`, `FALSE`, or `0` uses a static idle message. |
| `PISOLINO_SCENE` | `aquarium` | `aquarium`, `logo`, `hermit`, or `party`. |
| `PISOLINO_SHELLSAVER_ROOT` | `$ZSH` | Oh My Zsh directory containing `tools/shellsaver.zsh`. |
| `PISOLINO_BIN` | Installed plugin's `target/release/pisolino` | Optional helper executable override. |
| `PISOLINO_DEBUG` | Unset | Print state diagnostics when set, even to `0`; unset to disable. Export it for the helper. |

Missing or failed Shellsaver falls back to the static idle message.

## Set values for one launch

```zsh
PISOLINO_MINUTES=5 PISOLINO_SCENE=logo codex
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
