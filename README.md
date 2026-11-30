# Pisolino

[![CI](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml/badge.svg)](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](https://github.com/tonanywhere/pisolino#license)

Puts idle AI coding agents to sleep and wakes the same session with a keypress.

An agent you leave open keeps its process running for as long as the terminal tab lives, even after it has been waiting on you for hours. Pisolino frees an idle agent after a timeout and shows a sleep screen. A keypress resumes the exact same session.

Requires Linux, bash or Zsh, and a supported agent.

## Supported agents

Codex · Claude · OMP · Pi · OpenCode.
Version details are in [docs/compatibility.md](docs/compatibility.md).

## Install

### 1. Install Pisolino

```bash
curl -fsSL https://pisolino.dev/install.sh | sh
```

Prefer Cargo or building from source? See [docs/install.md](docs/install.md).

### 2. Turn it on

Add one line to your shell's rc file, then start a new shell.

**bash**, in `~/.bashrc`:

```bash
eval "$(pisolino init bash)"
```

**Zsh**, in `~/.zshrc`:

```zsh
eval "$(pisolino init zsh)"
```

## Use

Use your supported agents as you normally do.

## Sleep screen

Choose what you see while a session sleeps:

```bash
pisolino shellsaver list
pisolino shellsaver set aquarium
```

Some options need extra setup; see [docs/shellsavers.md](docs/shellsavers.md).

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

Pisolino is an independent project. It is not affiliated with, endorsed by, or
sponsored by OpenAI (Codex), Anthropic (Claude), or the maintainers of OMP, Pi,
and Opencode. Those names identify the agents whose protocols Pisolino
supervises.

## License

Pisolino is dual licensed under [MIT](LICENSE-MIT) or
[Apache-2.0](LICENSE-APACHE), at your option. The test-only packages under
`tests/vendor/` keep their upstream licenses — pyte LGPL-3.0, wcwidth MIT — see
[VENDORED.md](tests/vendor/VENDORED.md).
