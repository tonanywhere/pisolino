# Install

## Requirements

- Linux (x86_64 or aarch64) with bash or Zsh.
- At least one [supported agent](compatibility.md).
- `curl`, `tar`, and `sha256sum` (or `shasum`) for the quick install. The Herdr
  plugin install and build run the same installer, and the plugin also needs
  `git`.

## Quick install

```sh
curl -fsSL https://pisolino.dev/install.sh | sh
```

This puts `pisolino` and `pisolino-shell` in `~/.local/bin`; make sure that
folder is in your `PATH`. The installer never edits your shell files.

## Install with Cargo

Pick one:

```sh
cargo binstall pisolino
```

```sh
cargo install pisolino
```

The first downloads a ready-made binary; the second builds it. Either puts
`pisolino` in `~/.cargo/bin`, which must be in your `PATH`. Neither installs
`pisolino-shell`; use the quick install or the Herdr plugin for that.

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

## Use with Herdr

Herdr users can skip the rc line inside Herdr. Install pisolino as a Herdr
plugin, then make `pisolino-shell` the shell for new panes. These instructions
were verified with Herdr 0.9.5.

```sh
herdr plugin install tonanywhere/pisolino
```

Set `default_shell` under the existing `[terminal]` table in
`~/.config/herdr/config.toml`; create the table only if it is absent:

```toml
[terminal]
default_shell = "pisolino-shell"
```

`pisolino-shell` starts your `$SHELL` (`/bin/sh` when `$SHELL` is unset,
empty, not executable, or the launcher itself) and loads the same wrappers as
the rc line. It uses the Herdr server's `$SHELL`; a server started without
`SHELL` yields `/bin/sh`. Setting `default_shell` replaces any previous value,
so note it if you had one. Bash and Zsh are supported; any other `$SHELL`
starts unchanged. It never edits `~/.bashrc` or `~/.zshrc`.
`pisolino-shell` ships only in the release archive, so install it with the
plugin or `install.sh`; a Cargo or source build installs only the `pisolino`
binary.

If `~/.local/bin` is not on the Herdr server's `PATH`, use the absolute path:

```toml
[terminal]
default_shell = "/home/you/.local/bin/pisolino-shell"
```

The absolute path is needed only for `default_shell`; the launcher finds the
`pisolino` beside it, so `~/.local/bin` does not need to be on Herdr's `PATH`.

Run `herdr server reload-config` (or restart the Herdr server), then open a
new pane. Existing panes keep their current shell. `pisolino-shell` overrides
Herdr's `shell_mode` and always starts a non-login shell; `.zprofile`,
`.zlogin`, `~/.bash_profile`, and `~/.profile` are not read. Keeping the rc
line inside Herdr is harmless: the shims skip a second load when the wrappers
are already defined. Keep the rc line for terminals outside Herdr.

## Check it works

In a new Herdr pane (or a new terminal for the rc setup), use any agent you
have installed:

```bash
type codex
```

The answer should say `function`.

## Install somewhere else

```sh
curl -fsSL https://pisolino.dev/install.sh | PISOLINO_BIN_DIR="$HOME/bin" sh
```

`PISOLINO_VERSION` is the exact release tag (for example `vX.Y.Z`) and must
include `pisolino init` and `pisolino-shell`; the Herdr launcher is not in
releases before it shipped. `PISOLINO_RELEASE_URL` is the release base URL for
mirrors and tests and takes precedence over the tag. `PISOLINO_BIN_DIR`
defaults to `~/.local/bin`.

## Update

Run the install command again, then open a new terminal or a new Herdr pane.
For Cargo, run `cargo binstall pisolino` or `cargo install pisolino --force`.
For the Herdr plugin, re-run the quick install to move to a new release;
`herdr plugin update` re-runs the build only when the plugin repository
changed. Agents that are already running keep the old version until you
restart them.

## Install from source

Needs Rust and Cargo. From the repository folder:

```sh
just install
```

Run it again after pulling new changes. `just install` installs only the
`pisolino` binary; use the plugin or `install.sh` for `pisolino-shell`. To try
your changes in the current terminal without installing, run:

```zsh
source scripts/prepare-shell.zsh
```

## Uninstall

Remove the `eval` line from `~/.bashrc` or `~/.zshrc` first, so new shells stop
loading the wrappers. Then restore your previous `default_shell` value in
`~/.config/herdr/config.toml` (or remove the line if you had none) and run
`herdr server reload-config` (or restart the Herdr server). If you installed
pisolino as a Herdr plugin, uninstall it with
`herdr plugin uninstall tonanywhere.pisolino`; that does not delete the files
its build step installed. Close or reopen existing panes and terminals.

```sh
rm -f ~/.local/bin/pisolino ~/.local/bin/pisolino-shell
```

If you used `PISOLINO_BIN_DIR`, remove those two files from that folder
instead.

Only if installed with Cargo or `just install`:

```sh
cargo uninstall pisolino
```
