# Contributing to pisolino

pisolino supports Linux only. Prerequisites, individual checks, and the
integration-merge gate live in [docs/development.md](docs/development.md); the
test suites and their fixtures are described in [docs/testing.md](docs/testing.md).
Read [docs/architecture.md](docs/architecture.md) before changing adapters or
lifecycle behavior.

## Build and verify

```sh
cargo build --release
sh scripts/verify.sh
```

`verify.sh` is the full gate. Hosted CI runs most of it on a pull request;
`.github/workflows/ci.yml` lists the exact steps.
Live tests against real agents are maintainer-only and never part of the gate.

## Commits

Use Conventional Commits, an imperative subject, at most 70 characters, and no
body. Keep each commit focused on one purpose and include its tests and
documentation. The full rules are in [AGENTS.md](AGENTS.md).

## Pull requests

Describe the problem, the resulting behavior, and the checks you ran. Link
relevant issues and call out compatibility limits or checks you could not run.

Do not change the version in a pull request. The maintainer allocates it at
merge: patch for compatible fixes, minor for compatible features, and a
maintainer decision for breaking changes.

Do not edit `CHANGELOG.md`; it is generated from `feat`, `fix`, and `perf`
commit subjects at release.

## License

By submitting a contribution, you certify that you wrote it or have the right to
submit it, and you agree to license it under the same terms as pisolino:
MIT OR Apache-2.0, at the choice of whoever receives it.

## Security

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md).
