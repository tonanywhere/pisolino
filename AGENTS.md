# Repository Guidelines

## Project Structure & Module Organization

`pisolino` supervises idle Codex, OMP, Claude, Pi, and OpenCode clients and
resumes saved conversations. `shells/` provides the Zsh and bash agent shell
wrappers; `pisolino init bash|zsh` embeds and prints them.

- `src/adapter/`: agent-specific launch, configuration, and protocol handling.
- `src/supervisor.rs` and `src/lifecycle.rs`: event loop and hibernation decisions.
- `src/terminal.rs`, `src/transport.rs`, and `src/eintr.rs`: terminal control,
  WebSocket transport, and interrupted I/O handling.
- `src/**/*_tests.rs`: Rust unit tests, one sibling file per tested module,
  mounted with `#[cfg(test)] #[path = …] mod tests;`.
- `tests/`: Rust integration tests, shell wrapper tests, Python PTY tests, and
  fake agent fixtures.
- `docs/`: human documentation intended for publication in the repository.
- `.agents/`: all agent work artifacts, including plans, research, reviews,
  verification evidence, scratch files, and handoff notes. Apply this rule
  to delegated tasks too.

## External integrations

- Shell: wrappers in `shells/zsh/pisolino.plugin.zsh` and
  `shells/bash/pisolino.bash`, embedded by `src/init.rs` and printed with
  `pisolino init bash|zsh`. The Oh My Zsh scene shellsavers come from an Oh My
  Zsh checkout: <https://github.com/ohmyzsh/ohmyzsh>
  (`tools/shellsaver.zsh`); `cmatrix` comes from its own program.
- Adapters: Codex (`src/adapter/codex.rs`, upstream
  <https://github.com/openai/codex>), Claude, OMP, Pi, and OpenCode under
  `src/adapter/`. Supported agent protocol shapes are the `<agent>-<shape>`
  fixtures under `tests/fake-bin/`; that directory is the policy.
  `tests/fake-bin/cmatrix` is the bare-name shellsaver fixture, not an agent
  shape. Check upstream docs for current protocol/resume behavior when adding
  a shape.

## Build, Test, and Development Commands

Run from the repository root:

```sh
cargo build --release              # Build the executable used by Zsh and Python tests.
cargo test                         # Run Rust unit and integration tests.
cargo fmt --check                  # Check Rust formatting.
cargo clippy --all-targets -- -D warnings
bun run tests/omp_extension_runtime.ts     # OMP TypeScript runtime checks.
bun run tests/opencode_plugin_runtime.ts   # OpenCode TypeScript runtime checks.
zsh -n shells/zsh/pisolino.plugin.zsh
zsh tests/shells/zsh.zsh          # Verify Zsh wrapper arguments and errors.
bash -n shells/bash/pisolino.bash
bash tests/shells/bash.bash       # Verify bash wrapper arguments and errors.
sh tests/install.sh               # Verify the binary-only installer.
python3 tests/pty_harness.py        # Run terminal lifecycle integration tests.
```

See [docs/testing.md](docs/testing.md#live-codex-tests) for live agent tests,
which need a real agent CLI and are never part of the gate.

## Task Completion in Worktrees

- Before reporting development complete, run `sh scripts/verify.sh` from the
  task worktree. This checks the current files, including uncommitted edits,
  and stable version consistency between `Cargo.toml` and `Cargo.lock`.
  It does not require a version increase against another branch.
- Before integrating a local branch, the orchestrating agent must run
  `sh scripts/verify.sh --merge <dev-branch>` from the clean target worktree
  (normally `main`). This tests an isolated temporary merge into current HEAD
  and requires its stable package version to exceed the target's version.
  It does not modify or merge either original branch.
- Shipped behavior changes require matching versions in `Cargo.toml` and the
  root-package entry in `Cargo.lock`: patch for compatible fixes, minor for
  compatible features. Ask the maintainer about breaking changes. The integrator
  owns the final version decision; do not allocate versions independently of
  integration order or bump once per implementation commit.
- For documentation, tests, tooling, or behavior-preserving refactors, use
  `sh scripts/verify.sh --merge <dev-branch> --bump none` during integration.
  This requires an unchanged version relative to target HEAD; explain the
  exemption in the handoff. `--bump` is only available with `--merge`.
- Integrate one branch at a time. A colliding/stale version or merge conflict
  must be resolved in the candidate branch before retrying verification.
  Integrate only the exact target/source commit pair printed by a successful
  run. Rerun if either changes, including after rebases or version corrections.
- Report verification results, version decisions, and integration commit IDs
  when applicable. Failed or unavailable checks mean verification is incomplete.
- The scripts require Python 3.11+, run fake fixtures, and do not authorize live
  Codex requests. They are not automatic hooks; the agents/orchestrator must
  invoke them and require a successful gate before accepting integration.

## Coding Style & Naming Conventions

Use rustfmt for Rust formatting and snake_case for functions and modules.
Match existing indentation: four spaces in Rust, Python, `install.sh`, and
`tests/install.sh`; two in the shell wrappers, `tests/shells/*`, and
`scripts/prepare-shell.zsh`; tabs in `scripts/verify_checks.sh`.
Keep agent-specific behavior in adapters. Keep terminal and lifecycle behavior
shared.
No comments in source code, including rustdoc and tests. Put each fact in a
name, a test, `docs/`, or an ADR in `docs/adr/`. Script shebangs and `Usage:`
headers stay.

## Testing Guidelines

Use Rust's built-in test framework and Python `unittest`. Name tests after their
expected behavior. Cover protocol and lifecycle regressions, including terminal
restoration and owned-process cleanup. Rust unit tests live beside the module
they test, as `<module>_tests.rs`, declared with
`#[cfg(test)] #[path = "<module>_tests.rs"] mod tests;`, so they see that
module's private items without widening visibility. `tests/` holds only
integration tests and fixtures.

Build the release binary before running PTY tests. Set
`PISOLINO_SHELLSAVER_ROOT` to a directory containing `tools/shellsaver.zsh` if
automatic discovery fails. Use fake fixtures for routine verification. Run live
Codex tests only with explicit authorization; they can create model requests.

For manual end-to-end verification, source a wrapper in Zsh or bash and launch
an agent through it.

`pisolino` cannot hibernate a new empty conversation: Codex must complete its
first response and save a resumable turn. Wait for that response before testing
the idle timeout, hibernation, or wake/resume path. Set `PISOLINO_MINUTES=0`
when testing wrapper startup without hibernation.

## Commit & Pull Request Guidelines

History uses Conventional Commits, such as
`fix(adapter): accept --remote in codex resume commands`.
Use an imperative subject, at most 70 characters, and no body. Keep each commit
focused on one purpose. Include related tests and documentation.

Pull requests should describe the problem, resulting behavior, and checks run.
Link relevant issues and identify compatibility limits or omitted checks.

## Safety & Configuration

Support only the latest release. Release archives and settings from older
pisolino versions get no compatibility code.

Hibernate only confirmed idle sessions with saved history. Preserve the exact
resume ID and permission profile. Never replay initial prompts or attachments.
Cleanup must target owned client processes and preserve the shared server.
Do not change global shell configuration, Codex configuration, or folder trust
without explicit authorization.
