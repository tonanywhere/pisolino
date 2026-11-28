# Changelog

All notable changes to pisolino are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Dual MIT OR Apache-2.0 license, contributor guide, security policy, issue and
  pull request templates, and a changelog.
- Hosted CI running the build, lint, Rust and TypeScript, shell, installer, and
  terminal checks on pull requests and `main`.
- crates.io packaging metadata.
- A dependency license policy checked by `cargo deny` in the gate and hosted
  CI.
- `PISOLINO_DISABLED_AGENTS` in the Zsh and bash plugins: listed agents get no
  wrapper, and a listed agent's stale pisolino wrapper is removed on re-source.

### Changed

- Shell wrappers set `HERDR_AGENT` only inside Herdr panes (`HERDR_ENV=1`).
- Public support policy: only the latest release is supported.
- Live agent tests are documented as optional and maintainer-only.

### Security

- Installer checksum verification now falls back to `shasum -a 256` and reports
  distinct errors for a missing `SHA256SUMS`, a missing entry, or a mismatch.

## [0.13.0] - 2026-11-25

### Added

- Hibernation workflow documentation.

### Changed

- Supervised commands wrap only agents already on `PATH`.

[Unreleased]: https://github.com/tonanywhere/pisolino/compare/v0.13.0...HEAD
[0.13.0]: https://github.com/tonanywhere/pisolino/releases/tag/v0.13.0
