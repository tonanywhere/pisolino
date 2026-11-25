# Install

## Prerequisites

- Linux (x86_64 or aarch64).
- bash for the bash plugin, or Zsh 5.9 with an Oh My Zsh checkout for the Zsh
  plugin. Either shell can run supervised agents on its own.
- `curl`, `tar`, and `sha256sum` (or `shasum -a 256`).
- Optional: Shellsaver; see [configuration.md](configuration.md#settings).

## Quick install

```sh
curl -fsSL https://github.com/tonanywhere/pisolino/releases/latest/download/install.sh | sh
```

The script downloads the latest release for your architecture and verifies it
against the release `SHA256SUMS` before installing:

- the `pisolino` binary to `~/.local/bin`, which must be on `PATH`;
- the bash plugin to `~/.local/share/pisolino/pisolino.bash`;
- when an Oh My Zsh checkout is found, the plugin to
  `${ZSH_CUSTOM:-<checkout>/custom}/plugins/pisolino`.

A missing checksum entry or a hash mismatch aborts the install before anything
is installed.

A checkout is `$ZSH` when set, else `~/.oh-my-zsh`.

It never requires Zsh and does not edit `~/.bashrc` or `~/.zshrc`.

`PISOLINO_VERSION` must name a release that includes bash support. An older
archive is rejected before anything is installed.

### bash

Add the source line, then start a new shell:

```bash
echo 'source "$HOME/.local/share/pisolino/pisolino.bash"' >> ~/.bashrc
exec bash
```

Shellsaver is optional; see [configuration.md](configuration.md#settings).

### Zsh

Add `pisolino` to the existing `plugins=(...)` list, keeping the entries
already there, then start a new shell:

```zsh
plugins=(... pisolino)
```

```zsh
exec zsh
```

Both plugins compile nothing and start no supervisor during shell startup.
Wrappers are defined only for supported agents already on `PATH` when the plugin
is sourced. Export any `PATH` entries that hold your agents (such as
`~/.local/bin`, `nvm`, or `~/.bun/bin`) before sourcing the plugin (or loading
Oh My Zsh); if you install a new agent later, start a new shell to wrap it.

Installer settings, passed as environment variables to `sh`:

| Variable | Default | Effect |
| --- | --- | --- |
| `PISOLINO_VERSION` | latest | Release tag to install; must include bash support |
| `PISOLINO_BIN_DIR` | `~/.local/bin` | Binary destination |
| `PISOLINO_BASH_PLUGIN` | `~/.local/share/pisolino/pisolino.bash` | bash plugin destination |
| `ZSH_CUSTOM` | `<checkout>/custom` | Oh My Zsh custom directory, used when the checkout exists |
| `PISOLINO_RELEASE_URL` | GitHub release URL | Base URL override for mirrors and tests; takes precedence over `PISOLINO_VERSION` |

```sh
curl -fsSL https://github.com/tonanywhere/pisolino/releases/latest/download/install.sh | PISOLINO_BIN_DIR="$HOME/bin" sh
```

## Verify

bash:

```bash
bash -ic 'type -t codex omp claude pi opencode; command -v pisolino'
```

Zsh:

```zsh
zsh -ic 'whence -w codex omp claude pi opencode; whence -p pisolino'
```

Only installed agents on `PATH` print `function` (in Zsh, uninstalled agents
print `<name>: none`; in bash, `type -t` omits them), followed by the installed
binary path.

## Update

Rerun the quick install command. A running session keeps its old binary; see
[development.md](development.md#rebuild-and-reinstall) for restart rules.

## Install from source

Needs Rust and Cargo. From the repository root:

```zsh
just install   # or: cargo install --path . --locked --force
```

The binary lands in `~/.cargo/bin`. Then load one of the plugins:

bash (`~/.bashrc`):

```bash
source /path/to/pisolino/shells/bash/pisolino.bash
```

Zsh:

```zsh
ln -s "$PWD" "${ZSH_CUSTOM:-${ZSH:-$HOME/.oh-my-zsh}/custom}/plugins/pisolino"
```

Enable the Zsh plugin as in the quick install. Rerun `just install` after
pulling; rebuilding alone does not update the installed copy.

## Uninstall

```zsh
rm -f ~/.local/bin/pisolino
cargo uninstall pisolino 2>/dev/null || true   # source install
rm -f ~/.local/share/pisolino/pisolino.bash
rmdir ~/.local/share/pisolino 2>/dev/null || true
rm -rf "${ZSH_CUSTOM:-${ZSH:-$HOME/.oh-my-zsh}/custom}/plugins/pisolino"   # use unlink for a source-install symlink
```

If you overrode `PISOLINO_BIN_DIR` or `PISOLINO_BASH_PLUGIN`, remove those
paths instead of the defaults above.

Then remove the `source` line from `~/.bashrc` and `pisolino` from
`plugins=(...)` in `~/.zshrc`.
