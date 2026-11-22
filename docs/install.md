# Install

## Prerequisites

- Linux (x86_64 or aarch64) with Zsh 5.9 and an Oh My Zsh checkout.
- `curl`, `tar`, and `sha256sum`.
- Optional: `tools/shellsaver.zsh` inside `$ZSH` for the animated idle screen.

## Quick install

```zsh
curl -fsSL https://github.com/ton-anywhere/pisolino/releases/latest/download/install.sh | sh
```

The script downloads the latest release for your architecture, verifies its
checksum, and installs:

- the `pisolino` binary to `~/.local/bin`, which must be on `PATH`;
- the plugin to `${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino`.

It does not edit `~/.zshrc`. Add `pisolino` to the existing `plugins=(...)`
list, keeping the entries already there, then start a new shell:

```zsh
plugins=(... pisolino)
```

```zsh
exec zsh
```

The plugin compiles nothing and starts no supervisor during shell startup.

Installer settings, passed as environment variables to `sh`:

| Variable | Default | Effect |
| --- | --- | --- |
| `PISOLINO_VERSION` | latest | Release tag to install, such as `v0.4.2` |
| `PISOLINO_BIN_DIR` | `~/.local/bin` | Binary destination |
| `ZSH_CUSTOM` | `$ZSH/custom` | Oh My Zsh custom directory |

```zsh
curl -fsSL https://github.com/ton-anywhere/pisolino/releases/latest/download/install.sh | PISOLINO_VERSION=v0.4.2 sh
```

## Verify

```zsh
zsh -ic 'whence -w codex omp claude pi opencode; whence -p pisolino'
```

Expected output: `function` for each wrapper, then the installed binary path.

## Update

Rerun the quick install command. A running session keeps its old binary; see
[development.md](development.md#rebuild-and-reinstall) for restart rules.

## Install from source

Needs Rust and Cargo. From the repository root:

```zsh
just install   # or: cargo install --path . --locked --force
ln -s "$PWD" "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

The binary lands in `~/.cargo/bin`. Enable the plugin as in the quick install.
Rerun `just install` after pulling; rebuilding alone does not update the
installed copy.

## Uninstall

```zsh
rm -rf "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"   # use unlink for a source-install symlink
rm -f ~/.local/bin/pisolino                              # or: cargo uninstall pisolino
```

Then remove `pisolino` from `plugins=(...)` in `~/.zshrc`.
