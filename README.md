# pisolino

[![CI](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml/badge.svg)](https://github.com/tonanywhere/pisolino/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Closes an idle Codex, OMP, Claude, pi, or opencode terminal client and resumes
its saved conversation with a keypress. One small Rust supervisor runs per
managed terminal session; the agents' shared services keep running.

```zsh
codex   # supervised: hibernates after 15 idle minutes, Enter or a printable key wakes it
```

Requires Linux, with bash or Zsh. For the optional animated idle screen, see
[docs/configuration.md](docs/configuration.md#settings). Install the latest
release:

```sh
curl -fsSL https://github.com/tonanywhere/pisolino/releases/latest/download/install.sh | sh
```

Then load the plugin for your shell; see [docs/install.md](docs/install.md).

bash, add this line to `~/.bashrc`:

```bash
source "$HOME/.local/share/pisolino/pisolino.bash"
```

Zsh, add `pisolino` to `plugins=(...)` in `~/.zshrc`.

## Tasks

| I want to… | Read |
| --- | --- |
| Install the plugin | [docs/install.md](docs/install.md) |
| Update after pulling or merging | [docs/development.md](docs/development.md#rebuild-and-reinstall) |
| Start, hibernate, wake, or resume a session | [docs/usage.md](docs/usage.md) |
| Change timeouts or the shellsaver | [docs/configuration.md](docs/configuration.md) |
| Try a shellsaver without a session | [docs/usage.md](docs/usage.md#try-shellsavers) |
| Check what is supported and what is not | [docs/compatibility.md](docs/compatibility.md) |
| Fix a session that never hibernates | [docs/troubleshooting.md](docs/troubleshooting.md) |
| Build and run local CI from a checkout | [docs/development.md](docs/development.md) |
| Run the memory, terminal, or live test suites | [docs/testing.md](docs/testing.md) |
| Add support for another agent | [docs/architecture.md](docs/architecture.md) |

## Disclaimer

pisolino is an independent project. It is not affiliated with, endorsed by, or
sponsored by OpenAI (Codex), Anthropic (Claude), or the maintainers of OMP, pi,
and opencode. Those names identify the agents whose protocols pisolino
supervises.

## License

pisolino is MIT licensed; see [LICENSE](LICENSE). The test-only packages under
`tests/vendor/` keep their upstream licenses — pyte LGPL-3.0, wcwidth MIT — see
[VENDORED.md](tests/vendor/VENDORED.md).
