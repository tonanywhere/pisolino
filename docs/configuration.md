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
| `PISOLINO_SHELLSAVER` | `--shellsaver NAME` | `rmatrix`, unless changed with `pisolino shellsaver set NAME` | Idle screen shellsaver: `rmatrix`, `static`, `aquarium`, `logo`, `hermit`, `party`, or `cmatrix`. `static` prints the plain idle message. |
| `PISOLINO_SHELLSAVER_ROOT` | `--zsh-root DIR` | `$ZSH` when `PISOLINO_SHELLSAVER_ROOT` is unset or empty; none if both are unset | Oh My Zsh directory containing `tools/shellsaver.zsh`; used by the `aquarium`, `logo`, `hermit`, and `party` shellsavers. |
| `PISOLINO_BIN` | | `pisolino` on `PATH` | Optional helper executable override, read by the shell wrappers; see [architecture.md](architecture.md#shell-wrappers). The Herdr launcher sets it to the `pisolino` beside it when none is on `PATH` and it is not already set. |
| `PISOLINO_DISABLED_AGENTS` | | Unset | Agents that get no wrapper, separated by spaces, tabs, or newlines: `codex`, `omp`, `claude`, `pi`, `opencode`. Matching is exact and case-sensitive; unknown names are ignored silently. Read by the Zsh and bash shell wrappers at load, so a new shell or a re-source applies it; at load it also removes a listed agent's pisolino wrapper, identified by a body that calls `_pisolino_run`. Check the effect with `type <agent>`: a shell function is supervised, a binary path is not. |
| `PISOLINO_DEBUG` | | Unset | Append state diagnostics to the named file (for example `/tmp/pisolino.log`). `1` or `0` prints to stderr only when stderr is not the client's terminal. An unopenable file disables diagnostics and warns only on a non-terminal stderr. Unset to disable. It has no flag; export it for the helper. |

`~/.config/pisolino/config.toml` holds two keys:

| Key | Default | Meaning |
| --- | --- | --- |
| `shellsaver` | `"rmatrix"` | Saved with `pisolino shellsaver set NAME`; precedence, requirements, and fallback are in [shellsavers.md](shellsavers.md). |
| `pause_when_unfocused` | `true` | Whether `rmatrix` and `cmatrix` stop while the terminal is unfocused; see [shellsavers.md](shellsavers.md#pauses-when-you-look-away). Must be `true` or `false`. |

The file is read on every supervised launch and every
`pisolino shellsaver preview`, also when `--shellsaver` or
`PISOLINO_SHELLSAVER` picks the shellsaver. Invalid TOML therefore stops
those commands, and the error names the file. An invalid `shellsaver` value
in the file is reported only when the file supplies the shellsaver.

An invalid `PISOLINO_MINUTES` or `PISOLINO_SHELLSAVER` fails with its variable
name in front of the same error as its flag, such as
`PISOLINO_SHELLSAVER: unknown shellsaver`. `--help` and `--version` do not read
the variables or the config file.

## OpenCode 2 plugin overlay

Every supervised OpenCode launch sets a reporter for both majors. For OpenCode
2, `OPENCODE_CLI_CONFIG_CONTENT` carries a JSON overlay whose only key is
`plugins`: the entries from `<opencode config dir>/cli.json`, then the injected
reporter directory. Entries are copied verbatim except relative paths, which
become absolute against `OPENCODE_CONFIG_DIR` when set, else
`$XDG_CONFIG_HOME/opencode`, else `$HOME/.config/opencode`. Package names and
`-name` disable entries stay as written.

The overlay holds only `plugins` because OpenCode discards the whole overlay
when a field fails its schema, and because an overlay array replaces the
`cli.json` array instead of appending to it. A `cli.json` that cannot be read
or parsed leaves only the reporter.

If you already export `OPENCODE_CLI_CONFIG_CONTENT`, pisolino leaves it alone
and the launch is unsupervised; see
[compatibility.md](compatibility.md#opencode-adapter) for the launch rule.
Auto-discovered plugin directories under the OpenCode config directory or the
project still load.

## Shell wrappers

Shell wrappers and the wrapper contract live under `shells/`; the binary
prints them with `pisolino init bash|zsh`, and the wrapper contract is in
[architecture.md](architecture.md#shell-wrappers). For the Herdr-only setup
that avoids the rc line inside Herdr, see
[install.md](install.md#use-with-herdr).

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
