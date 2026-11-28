# Install

## Prerequisites

- Linux (x86_64 or aarch64).
- bash or Zsh 5.9. Either shell can run supervised agents on its own.
- `curl`, `tar`, and `sha256sum` (or `shasum -a 256`) for the quick install
  below.
- Optional: a Rust toolchain, for [Install with Cargo](#install-with-cargo)
  and [Install from a checkout](#install-from-a-checkout).
- Optional: Shellsaver; see [configuration.md](configuration.md#settings).

## Quick install

```sh
curl -fsSL https://pisolino.dev/install.sh | sh
```

The script downloads the latest release for your architecture and verifies it
against the release `SHA256SUMS` before installing the `pisolino` binary to
`~/.local/bin`, which must be on `PATH`.

A missing checksum entry or a hash mismatch aborts the install before the
binary is installed.

It never requires Zsh and does not edit `~/.bashrc` or `~/.zshrc`.

If another `pisolino` appears earlier on `PATH`, the installer warns that the
`eval` lines will run that binary instead.

`PISOLINO_VERSION` must name a release that includes `pisolino init`. An archive
without the binary is rejected before anything is installed.

## Install with Cargo

With a Rust toolchain, run one of these from any directory. Both install only
the binary, so enable the wrapper with the `eval` line below as usual.

```sh
cargo binstall pisolino   # prebuilt release binary, no build
cargo install pisolino    # builds from crates.io
```

Both write `pisolino` to `~/.cargo/bin`, which must be on `PATH`. The crate
carries `[package.metadata.binstall]`, so `cargo binstall` reads the same
`pisolino-<target>.tar.gz` release archive the install script downloads and
installs `pisolino/pisolino` from it. `cargo binstall` itself comes from
[cargo-binstall](https://github.com/cargo-bins/cargo-binstall); install it once
with `cargo install cargo-binstall --locked`.

## Enable the shell wrapper

The binary embeds the shell wrapper, so the rc line loads it from the installed
binary. Add one line, then start a new shell.

bash (`~/.bashrc`):

```bash
echo 'eval "$(pisolino init bash)"' >> ~/.bashrc
exec bash
```

Zsh (`~/.zshrc`):

```zsh
echo 'eval "$(pisolino init zsh)"' >> ~/.zshrc
exec zsh
```

With Oh My Zsh, the `eval` line works unchanged. To load the wrapper from a
plugin instead, create a one-line plugin and add `pisolino` to the existing
`plugins=(...)` list:

```zsh
mkdir -p "${ZSH_CUSTOM:-${ZSH:-$HOME/.oh-my-zsh}/custom}/plugins/pisolino"
echo 'eval "$(pisolino init zsh)"' > "${ZSH_CUSTOM:-${ZSH:-$HOME/.oh-my-zsh}/custom}/plugins/pisolino/pisolino.plugin.zsh"
```

Both wrappers compile nothing and start no supervisor during shell startup.
Wrappers are defined only for supported agents already on `PATH` when the
wrapper is loaded. Export any `PATH` entries that hold your agents (such as
`~/.local/bin`, `nvm`, or `~/.bun/bin`) before the rc line runs; if you install
a new agent later, start a new shell to wrap it.

Installer settings, passed as environment variables to `sh`:

| Variable | Default | Effect |
| --- | --- | --- |
| `PISOLINO_VERSION` | latest | Release tag to install; must include `pisolino init` |
| `PISOLINO_BIN_DIR` | `~/.local/bin` | Binary destination |
| `PISOLINO_RELEASE_URL` | GitHub release URL | Base URL override for mirrors and tests; takes precedence over `PISOLINO_VERSION` |

```sh
curl -fsSL https://pisolino.dev/install.sh | PISOLINO_BIN_DIR="$HOME/bin" sh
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

Rerun the quick install command. The rc line needs no change: the newly
installed binary supplies the wrapper. A Cargo install updates the same way:
rerun `cargo binstall pisolino` or `cargo install pisolino --force`. A running
Codex client keeps its old binary; a Claude client picks up the new one on its
next hook. See [development.md](development.md#rebuild-and-reinstall) for
restart rules. Start a new shell to load the updated wrapper.

An Oh My Zsh plugin copied by an older release is not updated: replace its
`pisolino.plugin.zsh` with a file containing `eval "$(pisolino init zsh)"`,
then start a new shell.

A bash plugin installed by an older release is also left in place: replace the
`source "$HOME/.local/share/pisolino/pisolino.bash"` line in `~/.bashrc` with
`eval "$(pisolino init bash)"`, then delete `~/.local/share/pisolino`.

## Install from a checkout

Needs Rust and Cargo. From the repository root:

```zsh
just install   # or: cargo install --path . --locked --force
```

The binary lands in `~/.cargo/bin`. Enable it with the same `eval` line as
above, with `~/.cargo/bin` on `PATH`. For local development, run
`source scripts/prepare-shell.zsh` from the checkout instead; it builds the
binary and loads the wrappers for that shell.

Rerun `just install` after pulling; rebuilding alone does not update the
installed copy.

## Uninstall

```zsh
rm -f ~/.local/bin/pisolino
cargo uninstall pisolino 2>/dev/null || true   # any Cargo install: binstall, crates.io, or checkout
rm -rf ~/.local/share/pisolino   # optional older bash plugin
rm -rf "${ZSH_CUSTOM:-${ZSH:-$HOME/.oh-my-zsh}/custom}/plugins/pisolino"   # optional Oh My Zsh plugin
```

If you overrode `PISOLINO_BIN_DIR`, remove that path instead of the default
above.

Then remove the `eval` line (or the older `source` line) from `~/.bashrc` or
`~/.zshrc`, and `pisolino` from `plugins=(...)` if you used the Oh My Zsh
plugin.
