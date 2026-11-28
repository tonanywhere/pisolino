# Development and local CI

Run every command from the repository root.

## Prerequisites

- Rust and Cargo, with the locked dependency cache already provisioned. Cargo
  runs offline; missing dependencies fail instead of downloading. Run
  `cargo fetch` once from a network-connected shell to provision it. The
  toolchain is pinned in `rust-toolchain.toml`; rustup installs that version
  and its Clippy and rustfmt components on first use.
- Zsh and bash; a missing shell is skipped by the gate (see
  [testing.md](testing.md#shell-wrapper-tests)).
- Python 3.11+.
- `curl`, for the installer test.
- Bun, for the OMP and opencode TypeScript runtime checks
  (`tests/omp_extension_runtime.ts`, `tests/opencode_plugin_runtime.ts`). The
  gate fails when Bun is missing.
- Node 22.19 or newer, for the pi TypeScript runtime checks
  (`tests/pi_extension_runtime.ts`). The gate fails when Node is missing.
- An Oh My Zsh checkout containing `tools/shellsaver.zsh`. It is not vendored
  here; see [testing.md](testing.md#shellsaver-discovery).

## Run the local CI entry point

```zsh
sh scripts/verify.sh
```

It checks the current working tree, including uncommitted edits, and requires
the version in `Cargo.toml` to match the root package in `Cargo.lock`. It does
not require a version increase against any other branch.

`just verify` runs the same script; `just verify BRANCH [required|none]` runs
the merge check described below.

It runs the verification-tool regressions, formatting, Clippy, Rust tests, the
release build, the OMP and opencode TypeScript runtime checks through Bun, the
pi TypeScript runtime checks through Node, Zsh and bash wrapper checks, the
installer test, and the fixture PTY tests. It stops at the first failure and
never runs live Codex, OMP, pi, or Claude tests.

## Test a local build in this shell

```zsh
# EDIT: absolute path to the checkout
source scripts/prepare-shell.zsh
```

The script builds that checkout's release binary, sets `PISOLINO_BIN`, sets
`PISOLINO_MINUTES=0.2` (12 seconds), sets `PISOLINO_SHELLSAVER=static`, and
loads its `codex`, `omp`, `claude`, `pi`, and `opencode` wrappers. Unset or
override those variables when a test needs other values.
It launches no agent and changes no global configuration.

Launch an agent yourself when ready. An eligible saved session must be idle
before the timer starts; see [usage.md](usage.md#before-hibernation-can-happen).

## Run individual checks

Formatting, lints, and Rust tests:

```zsh
cargo fmt --manifest-path Cargo.toml --check &&
  cargo clippy --manifest-path Cargo.toml --all-targets -- -D warnings &&
  cargo test --manifest-path Cargo.toml
```

Dependency licenses, using the policy in `deny.toml`. The gate runs this check
when `cargo-deny` is installed:

```zsh
cargo install cargo-deny --locked   # once
cargo deny check licenses
```

Shell wrapper checks:

```zsh
cargo build --release
zsh -n shells/zsh/pisolino.plugin.zsh && zsh tests/shells/zsh.zsh
bash -n shells/bash/pisolino.bash && bash tests/shells/bash.bash
sh tests/install.sh
```

Terminal integration tests, after `cargo build --release`:

```zsh
python3 tests/pty_harness.py
```

# Merging to main

## Check a merge

**STOP: read before running.** This executes candidate code. It is not a
sandbox for untrusted branches. Run it from a **clean checkout of the target
branch**, normally `main`. Only committed source changes are included. Merge
one branch at a time.

```zsh
# EDIT: branch to verify; run from the clean target checkout
sh scripts/verify.sh --merge feature/example
```

The script pins target HEAD and the local source branch to exact commit IDs,
builds their merge in a disposable local clone, and runs checks on the combined
tree. The check list and version policy come from the invoking checkout. The
temporary clone is removed on normal success, failure, or keyboard interruption;
neither original branch, index, nor worktree registry is changed. No merge is
performed.

`verify_merge.py` clears inherited Git repository variables (`GIT_DIR`,
`GIT_WORK_TREE`, and similar), so the caller's repository cannot redirect the
clone. `verify.sh` runs it with `python3 -B`, so an import cache cannot dirty
the target before its cleanliness check. Shellsaver discovery resolves a sibling
`ohmyzsh` against the invoking checkout, because the temporary clone has no
siblings.

A merge requires the merged stable version to exceed target HEAD and match
`Cargo.lock`.

## Skip the version bump

For documentation, tests, tooling, and behavior-preserving refactors:

```zsh
sh scripts/verify.sh --merge tooling/example --bump none
```

The version must then stay unchanged relative to target HEAD. Explain the
exemption in the pull request. `--bump` is valid only together with `--merge`.

## After a successful check

Merge only the printed target/source commit pair. Rerun verification if
either commit changes, including after a rebase or version correction.

Whoever merges allocates versions: patch for compatible fixes, minor for
compatible features, and ask the maintainer about breaking changes. The gate
checks ordering, not whether a bump's size matches the change, and never edits
versions. After one branch lands, a rerun catches a parallel task that picked
the same next version.

Maintainer only: `just bump-patch` or `just bump-minor` on the clean candidate
branch updates `Cargo.toml`, `Cargo.lock`, and `CHANGELOG.md` (via `git cliff`,
rules in `cliff.toml`) and commits them. After the merge, `just tag` tags
`main` and pushes the tag, which starts the release workflow.

## Rebuild and reinstall

Run from the checkout:

```zsh
just build     # target/release/pisolino, for PISOLINO_BIN testing
just install   # copy to ~/.cargo/bin, which the wrappers find on PATH
```

A running Codex client keeps the binary it started with; a Claude client
does not, because each hook re-execs the on-disk path captured at launch.
Restart a Claude client after reinstalling.

## Publish a release

After the version bump lands on `main` and is pushed, run from a clean `main`
that matches `origin/main`:

```zsh
just tag
```

It tags `v$(just version)` and pushes only that tag. It refuses an existing
tag, so each release needs a new bump.

`.github/workflows/release.yml` checks that the tag matches `Cargo.toml`,
builds static musl binaries for x86_64 and aarch64, and publishes them with
`SHA256SUMS` and `install.sh` as a GitHub release. The quick install in
[install.md](install.md) downloads the latest release.

After the GitHub release succeeds, a final job publishes the same version to
crates.io with `cargo publish --locked`, so `cargo install pisolino` and
`cargo binstall pisolino` resolve it. The job needs a crates.io API token with
publish scope in the repository secret `CARGO_REGISTRY_TOKEN`. Without that
secret only this job fails; the GitHub release and its archives stand.

The repository must be public before the first tag. `install.sh` and
`cargo binstall` download release archives without credentials, and readers
without access cannot open the crate page's repository links or the CI badge,
so a private repository answers them with 404. `cargo install pisolino` still
works from crates.io.
