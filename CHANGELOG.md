# Changelog

All notable changes to pisolino are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.22.0] - 2026-12-09

### Added

- **opencode**: Support OpenCode 2 TUI sessions

## [0.21.0] - 2026-12-03

### Added

- **herdr**: Add pisolino-shell launcher
- **install**: Install pisolino-shell with the binary
- **herdr**: Add plugin manifest
- **version**: Require herdr manifest to match Cargo version

## [0.19.0] - 2026-12-02

### Added

- **shellsaver**: Pause draw-only shellsavers while unfocused
- **shellsaver**: Add pause_when_unfocused config key

## [0.18.0] - 2026-12-01

### Added

- **shellsaver**: Add embedded rmatrix shellsaver
- **config**: Default shellsaver to rmatrix

## [0.16.1] - 2026-11-28

### Added

- **agents**: Run codex with piped stdin unsupervised

## [0.16.0] - 2026-11-28

### Added

- **init**: Print shell wrappers from pisolino init
- **install**: Copy only the binary and print init lines
- **install**: Warn when another pisolino shadows the new one

## [0.15.4] - 2026-11-28

### Fixed

- **adapter**: Classify codex launch options in one table
- **adapter**: Stop replaying codex permission options

## [0.15.3] - 2026-11-28

### Added

- **idle-screen**: Say wake instead of resume in the prompt
- **supervisor**: Print one resume hint wording
- Dual license MIT OR Apache-2.0

### Fixed

- **codex**: Say session in the missing resume target error

## [0.15.0] - 2026-11-28

### Added

- **shells**: Let the bash plugin skip disabled agents

## [0.14.0] - 2026-11-27

### Added

- **shells**: Let the Zsh plugin skip disabled agents

### Changed

- **shells**: Check disabled agents without a subshell

### Fixed

- **shell**: Set Herdr agent hint only inside Herdr panes

## [0.13.1] - 2026-11-25

### Fixed

- **install**: Verify release checksums with shasum fallback

## [0.13.0] - 2026-11-25

### Added

- **pisolino**: Wrap only agents already on PATH

## [0.12.0] - 2026-11-25

### Added

- **shellsaver**: Save the shellsaver choice in a config file

## [0.11.0] - 2026-11-25

### Added

- **shellsaver**: Resolve a name into the idle screen

## [0.10.0] - 2026-11-24

### Added

- **shellsaver**: List and preview built-in shellsavers

### Fixed

- **zsh**: Export shellsaver root from ZSH

## [0.9.0] - 2026-11-24

### Added

- **shellsaver**: Select idle screen savers by name

## [0.8.0] - 2026-11-23

### Added

- **bash**: Add bash agent wrappers
- **installer**: Install the bash plugin without requiring Zsh

## [0.7.1] - 2026-11-23

### Added

- Add idle Codex session supervisor
- **config**: Accept common falsy values for shellsaver
- **plugin**: Supervise interactive codex launches by default
- **codex**: Route commands without rejecting launch options
- Add OMP support
- **vendor**: Add pyte terminal emulator for stdlib-only pty tests
- **vendor**: Add wcwidth for TUI space width
- **codex**: Print resume hint for saved sessions
- **cli**: Add version flags and clearer argument errors
- Add Claude Code agent adapter
- **codex**: Add per-profile config layering via an owned app server
- **idle**: Classify idle-screen input into wake keys
- **just**: Add version bump and release recipes
- **pi**: Supervise pi sessions with hibernation and resume
- **adapter**: Add opencode lifecycle adapter
- **shell**: Add opencode zsh wrapper
- **config**: Read settings from the environment
- **plugin**: Drop settings flags from zsh wrappers

### Changed

- **adapter**: Parse protocol metadata without json trees
- **supervisor**: Poll with a fixed descriptor array
- **transport**: Reclaim oversized websocket buffers

### Fixed

- **adapter**: Accept --remote in codex resume commands
- **supervisor**: Move session diagnostics out of terminal output
- **plugin**: Expose supervised Codex to Herdr
- **adapter**: Allow interactive codex resume
- **adapter**: Recognize -help and -version
- **wake**: Recover omp after transport loss
- **plugin**: Find helper on PATH
- **supervisor**: Stop idle shutdown busy loop
- **codex**: Add /resume command support
- **adapter**: Run extra handshakes off the event loop
- **claude**: Find the transcript of a resumed session
- **omp**: Keep exit-drain reply for the client until it exits
- **test**: Check zsh unset option in prepare-shell test

[0.22.0]: https://github.com/tonanywhere/pisolino/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/tonanywhere/pisolino/compare/v0.19.0...v0.21.0
[0.19.0]: https://github.com/tonanywhere/pisolino/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/tonanywhere/pisolino/compare/v0.17.2...v0.18.0
[0.16.1]: https://github.com/tonanywhere/pisolino/compare/v0.16.0...v0.16.1
[0.16.0]: https://github.com/tonanywhere/pisolino/compare/v0.15.4...v0.16.0
[0.15.4]: https://github.com/tonanywhere/pisolino/compare/v0.15.3...v0.15.4
[0.15.3]: https://github.com/tonanywhere/pisolino/compare/v0.15.0...v0.15.3
[0.15.0]: https://github.com/tonanywhere/pisolino/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/tonanywhere/pisolino/compare/v0.13.1...v0.14.0
[0.13.1]: https://github.com/tonanywhere/pisolino/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/tonanywhere/pisolino/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/tonanywhere/pisolino/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/tonanywhere/pisolino/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/tonanywhere/pisolino/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/tonanywhere/pisolino/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/tonanywhere/pisolino/compare/v0.7.1...v0.8.0
[0.7.1]: https://github.com/tonanywhere/pisolino/releases/tag/v0.7.1

