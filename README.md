# pisolino

[![CI](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml/badge.svg)](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/tonanywhere/pisolino#license)

Closes an idle AI agent terminal client and resumes
its saved session with a keypress. One small Rust supervisor runs per
terminal; the agents' shared servers keep running.

Requires Linux, bash or Zsh, and at least one supported agent CLI on `PATH`.

## Supported agents

Codex · Claude · OMP · Pi · OpenCode.
Version limits are in [docs/compatibility.md](docs/compatibility.md).

## Install

### 1. Install the binary (pick one)

**Release** (recommended):

```bash
curl -fsSL https://pisolino.dev/install.sh | sh
```

**Prebuilt binary through Cargo:**

```bash
cargo binstall pisolino
```

**Build from crates.io** (needs Rust):

```bash
cargo install pisolino
```

**Build from a checkout** (needs Rust, Cargo, and
[`just`](https://github.com/casey/just)):

```bash
git clone https://github.com/tonanywhere/pisolino.git
cd pisolino
just install
```

### 2. Enable the shell wrapper (pick your shell)

Add one line to your shell's rc file, then start a new shell.

**bash**, in `~/.bashrc`:

```bash
eval "$(pisolino init bash)"
```

**Zsh**, in `~/.zshrc`:

```zsh
eval "$(pisolino init zsh)"
```

With Oh My Zsh, either use that `eval` line or create
`$ZSH_CUSTOM/plugins/pisolino/pisolino.plugin.zsh` containing
`eval "$(pisolino init zsh)"` and add `pisolino` to `plugins=(...)`.

A wrapper exists only for agents already on `PATH` when the wrapper loads, so
export your agents' directories before starting the shell. Install options,
verification, and uninstall are in [docs/install.md](docs/install.md).

## Use

```zsh
codex   # supervised: hibernates after 15 idle minutes; Enter or a printable key wakes it
```

`omp`, `claude`, `pi`, and `opencode` are wrapped the same way.

## Shellsaver

While a session is hibernated, pisolino shows an idle screen. See what this
machine can run, then pick one:

```bash
pisolino shellsaver list
pisolino shellsaver set aquarium
```

`static` is the default. The Oh My Zsh scenes and `cmatrix` need a little
setup; see [docs/shellsavers.md](docs/shellsavers.md).

## Tasks

| I want to… | Read |
| --- | --- |
| Install and enable the shell wrapper | [docs/install.md](docs/install.md) |
| Update an installed release | [docs/install.md](docs/install.md#update) |
| Reinstall after rebuilding a checkout | [docs/development.md](docs/development.md#rebuild-and-reinstall) |
| Start, hibernate, wake, or resume a session | [docs/usage.md](docs/usage.md) |
| Change the idle timer | [docs/configuration.md](docs/configuration.md) |
| Choose, set up, or try a shellsaver | [docs/shellsavers.md](docs/shellsavers.md) |
| Check what is supported and what is not | [docs/compatibility.md](docs/compatibility.md) |
| Know the known limitations | [docs/limitations.md](docs/limitations.md) |
| Fix a session that never hibernates | [docs/troubleshooting.md](docs/troubleshooting.md) |
| Build and run local CI from a checkout | [docs/development.md](docs/development.md) |
| Run the memory, terminal, or live test suites | [docs/testing.md](docs/testing.md) |
| Add support for another agent | [docs/architecture.md](docs/architecture.md) |

## Disclaimer

pisolino is an independent project. It is not affiliated with, endorsed by, or
sponsored by OpenAI (Codex), Anthropic (Claude), or the maintainers of OMP, Pi,
and Opencode. Those names identify the agents whose protocols pisolino
supervises.

## License

pisolino is dual licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option. The test-only packages under
`tests/vendor/` keep their upstream licenses — pyte LGPL-3.0, wcwidth MIT — see
[VENDORED.md](tests/vendor/VENDORED.md).
