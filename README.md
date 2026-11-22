# pisolino

Closes an idle Codex, OMP, Claude, pi, or opencode terminal client and resumes
its saved conversation with a keypress. One small Rust supervisor runs per
managed terminal session; the agents' shared services keep running.

```zsh
codex   # supervised: hibernates after 15 idle minutes, Enter or a printable key wakes it
```

Requires Linux, Zsh, and Oh My Zsh. Install the latest release:

```zsh
curl -fsSL https://github.com/ton-anywhere/pisolino/releases/latest/download/install.sh | sh
```

Then add `pisolino` to `plugins=(...)` in `~/.zshrc`; see
[docs/install.md](docs/install.md).

## Tasks

| I want to… | Read |
| --- | --- |
| Install the plugin | [docs/install.md](docs/install.md) |
| Update after pulling or merging | [docs/development.md](docs/development.md#rebuild-and-reinstall) |
| Start, hibernate, wake, or resume a session | [docs/usage.md](docs/usage.md) |
| Change timeouts, scene, or Shellsaver | [docs/configuration.md](docs/configuration.md) |
| Check what is supported and what is not | [docs/compatibility.md](docs/compatibility.md) |
| Fix a session that never hibernates | [docs/troubleshooting.md](docs/troubleshooting.md) |
| Build and run local CI from a checkout | [docs/development.md](docs/development.md) |
| Run the memory, terminal, or live test suites | [docs/testing.md](docs/testing.md) |
| Add support for another agent | [docs/architecture.md](docs/architecture.md) |
| Read past verification records | [docs/verification/](docs/verification/) |
