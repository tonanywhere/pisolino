# Install

## Requirements

- Linux (x86_64 or aarch64) with bash or Zsh.
- At least one [supported agent](compatibility.md).
- `curl`, `tar`, and `sha256sum` for the quick install.

## Quick install

```sh
curl -fsSL https://pisolino.dev/install.sh | sh
```

This puts `pisolino` in `~/.local/bin`; make sure that folder is in your
`PATH`. The installer never edits your shell files.

## Install with Cargo

Pick one:

```sh
cargo binstall pisolino
```

```sh
cargo install pisolino
```

The first downloads a ready-made binary; the second builds it. Either puts
`pisolino` in `~/.cargo/bin`, which must be in your `PATH`.

## Turn it on

Add one line to your shell's config file, then open a new terminal.

For bash, add this to `~/.bashrc`:

```bash
eval "$(pisolino init bash)"
```

For Zsh, add this to `~/.zshrc`:

```zsh
eval "$(pisolino init zsh)"
```

This also works with Oh My Zsh. Install your agents before opening the new
terminal; an agent installed later needs another new terminal.

## Check it works

Use any agent you have installed:

```bash
type codex
```

The answer should say `function`.

## Install somewhere else

```sh
curl -fsSL https://pisolino.dev/install.sh | PISOLINO_BIN_DIR="$HOME/bin" sh
```

`PISOLINO_VERSION` picks a release other than the latest; it must include
`pisolino init`. `PISOLINO_BIN_DIR` defaults to `~/.local/bin`.
`PISOLINO_RELEASE_URL` overrides the release base URL, for mirrors and tests.

## Update

Run the install command again, then open a new terminal. For Cargo, run
`cargo binstall pisolino` or `cargo install pisolino --force`. Agents that are
already running keep the old version until you restart them.

## Install from source

Needs Rust and Cargo. From the repository folder:

```sh
just install
```

Run it again after pulling new changes. To try your changes in the current
terminal without installing, run:

```zsh
source scripts/prepare-shell.zsh
```

## Uninstall

```sh
rm -f ~/.local/bin/pisolino
cargo uninstall pisolino
```

Then remove the `eval` line from `~/.bashrc` or `~/.zshrc`. If you used
`PISOLINO_BIN_DIR`, remove the binary from that folder instead.
