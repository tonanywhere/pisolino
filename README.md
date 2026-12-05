# Pisolino

[![CI](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml/badge.svg)](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/tonanywhere/pisolino)](https://github.com/tonanywhere/pisolino/releases/latest)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/tonanywhere/pisolino#license)

Puts idle AI coding agents to sleep and wakes the exact same session with a
keypress, in the same pane.

A single Rust binary between your shell and your agent, with an idle screen
while a session sleeps.

Pisolino never connects to the internet and sends no telemetry. It only talks
to your agent over local sockets.

Works on Linux with bash or Zsh, in a terminal or in Herdr. macOS and other
systems are not supported.

## Supported agents

Codex · Claude · OMP · Pi · OpenCode.
Version details are in [docs/compatibility.md](docs/compatibility.md).

## Install

### Install in a terminal

```bash
curl -fsSL https://pisolino.dev/install.sh | sh
```

The script downloads the latest release and checks its SHA-256 checksum.
You can [read it first](https://pisolino.dev/install.sh). Prefer Cargo or
building from source? See [docs/install.md](docs/install.md).

Then add one line to your shell's rc file and start a new shell.

**bash**, in `~/.bashrc`:

```bash
eval "$(pisolino init bash)"
```

**Zsh**, in `~/.zshrc`:

```zsh
eval "$(pisolino init zsh)"
```

### Install as a Herdr plugin

```bash
herdr plugin install tonanywhere/pisolino
```

The plugin installs `pisolino` and `pisolino-shell`; it needs `git`, `curl`,
`tar`, and `sha256sum` (or `shasum`), but no Rust toolchain. Herdr needs no
`herdr integration install`. Add this to `~/.config/herdr/config.toml`:

```toml
[terminal]
default_shell = "pisolino-shell"
```

Then reload Herdr and open a new pane; no `.bashrc`/`.zshrc` edit needed, and
it works in bash and Zsh. Details: [Herdr setup](docs/install.md#use-with-herdr).

## Use

Start your agent the way you always do. Pisolino stays out of the way.

When a session sits idle for 15 minutes, Pisolino puts the agent to sleep and
frees its memory. Press any key to wake it: the same session comes back,
exactly where you left it.

A brand-new session can only sleep after the agent has answered your first
message, because until then there is nothing saved to come back to.

## Sleep screen (shellsaver)

Choose what you see while a session sleeps:

```bash
pisolino shellsaver list
pisolino shellsaver set aquarium
```

Some options need extra setup; see [docs/shellsavers.md](docs/shellsavers.md).
The default is `rmatrix`, the built-in matrix rain; run
`pisolino shellsaver set static` for the plain screen.

## Guides

| I want to… | Read |
| --- | --- |
| Install and enable the shell wrapper | [docs/install.md](docs/install.md) |
| Update an installed release | [docs/install.md](docs/install.md#update) |
| Start, sleep, wake, or resume a session | [docs/usage.md](docs/usage.md) |
| Change how long before a session sleeps | [docs/configuration.md](docs/configuration.md) |
| Choose, set up, or try a shellsaver | [docs/shellsavers.md](docs/shellsavers.md) |
| Check which agent versions are supported | [docs/compatibility.md](docs/compatibility.md) |
| See known limitations | [docs/limitations.md](docs/limitations.md) |
| Fix a session that never sleeps | [docs/troubleshooting.md](docs/troubleshooting.md) |

## Contributing

| I want to… | Read |
| --- | --- |
| Build and run local CI from a checkout | [docs/development.md](docs/development.md) |
| Reinstall after rebuilding a checkout | [docs/development.md](docs/development.md#rebuild-and-reinstall) |
| Run the memory, terminal, or live test suites | [docs/testing.md](docs/testing.md) |
| Add support for another agent | [docs/architecture.md](docs/architecture.md) |

## Disclaimer

Pisolino is an independent project. It is not affiliated with, endorsed by, or
sponsored by OpenAI (Codex), Anthropic (Claude), or the maintainers of OMP, Pi,
and OpenCode. Those names identify the agents whose protocols Pisolino
supervises.

## License

Pisolino is dual licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option. The test-only packages under
`tests/vendor/` keep their upstream licenses — pyte LGPL-3.0, wcwidth MIT — see
[VENDORED.md](tests/vendor/VENDORED.md).
