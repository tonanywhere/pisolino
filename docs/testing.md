# Test suites

Run every command from the repository root. Build the release binary first:

```zsh
cargo build --release
```

Python is used only by test fixtures. They use the standard library plus
vendored test-only packages under `tests/vendor/` (no pip installs) and a fixture
Codex app server; no live model calls happen unless you run the live test below.

Live tests against real agents are optional and maintainer-only: they create
real model requests and never run in the gate. The fixtures are the gate: they
are what `scripts/verify.sh` and hosted CI run, and what a pull request must
pass. See [Fixtures](#fixtures).

The Oh My Zsh scene tests additionally need an external Oh My Zsh checkout; the
`cmatrix` tests use `tests/fake-bin/cmatrix`. See
[Shellsaver discovery](#shellsaver-discovery).

## Shellsaver discovery

The Oh My Zsh scene tests need an Oh My Zsh checkout with
`tools/shellsaver.zsh`. The scripts use `PISOLINO_SHELLSAVER_ROOT` or `ZSH` when
set. Otherwise they check `../ohmyzsh/`, then `~/.oh-my-zsh/`.

To use another checkout:

```zsh
# EDIT: path to your Oh My Zsh checkout
PISOLINO_SHELLSAVER_ROOT=/path/to/ohmyzsh python3 tests/pty_harness.py
```

The same variable applies to `sh scripts/verify.sh`. The scene lifecycle tests
fail if the checkout is missing; they do not silently skip.

## Shell wrapper tests

Each shell wrapper has a contract test, run with and without `HERDR_ENV=1`.
The gate syntax-checks each wrapper and runs its test; a shell not installed is
reported as skipped, never as passed. Each test also loads the wrapper through
`pisolino init` from a directory outside the checkout.

```zsh
zsh tests/shells/zsh.zsh
```

```bash
bash tests/shells/bash.bash
```

The Herdr launcher has its own contract test. It applies the same freshness
check as the lifecycle harness and covers zsh and bash startup, a custom
`ZDOTDIR`, an rc file that already evaluates `pisolino init`, a missing or
failing `pisolino`, an unknown or invalid `$SHELL`, and `HERDR_AGENT` staying
unset:

```sh
sh tests/shells/herdr.sh
```

The gate syntax-checks and runs this test.

The installer test builds a local release archive in a temporary directory,
checks a clean install, an install with an Oh My Zsh checkout, and an install
shadowed by another `pisolino` on `PATH`, and checks that a checksum mismatch,
an archive without the binary or `pisolino-shell`, and a release that cannot
provide `pisolino init` are rejected before anything is installed:

```sh
sh tests/install.sh
```

## Terminal lifecycle tests

```zsh
python3 tests/pty_harness.py
```

Covers terminal restoration and owned-process cleanup with the fixtures. These
tests require Linux `/proc`; they skip elsewhere. The harness runs the binary
under `setsid --ctty` (from util-linux) so each supervisor run has a controlling
terminal; a Python `preexec_fn` would deadlock after fork. A hung supervisor
run's process group is killed so no server outlives a test. It also fails if
`target/release/pisolino` is older than `Cargo.toml`, `Cargo.lock`, the
non-test `src/**/*.rs`, or the embedded `shells/bash` and `shells/zsh`
wrappers, so a stale build cannot produce a green run. Unit-test siblings
(`src/**/*_tests.rs`) are ignored because a release build does not compile
them.

## Screen snapshots

The lifecycle harness renders each supervisor run's captured PTY bytes through
the vendored `pyte` terminal emulator and asserts on the rendered screen: the
120x40 text grid, the cursor position, and the tracked DEC private mode flags
(1049, 1000, 1002, 1003, 1006, 2004). Byte-marker `wait()` calls still gate
timing; snapshots pin the visual result at those points, not mid-stream
rendering.

Expected screens live in `tests/golden/`, one file per scenario, named after
the test method. A golden starts with generated `#` provenance lines
(`scenario`, `agent`, `fixture shapes`, `grid`), then the screen text, then
`cursor=(x, y)` and `modes=[...]`. The comparator diffs the whole file, so a
stale shape, agent, or grid fails the gate too.

A plain run compares against the goldens and fails with a unified diff:

```zsh
python3 tests/pty_harness.py
```

Regenerate after an intended visual change:

```zsh
python3 tests/pty_harness.py --update-golden LifecycleTests.test_name
```

The flag rewrites the whole file, header included. Running through
`python -m unittest` or `pytest` skips the script entry point, so set
`UPDATE_GOLDEN=1` there instead. Review the diff before
committing, then run the harness twice: the second run must produce no diff. A
golden diff that appears without an intended behavior change is a regression,
not churn to regenerate. Accepting a diff is a deliberate act.

Snapshots are normalized before they are written: fixture session IDs become
`<SESSION>`, per-run temporary directories become `<TMP>`, and the checkout
path becomes `<ROOT>`. Add a normalization rule when a new nondeterministic
value reaches the screen. Normalizing bytes before rendering makes goldens
machine-independent, but a path replaced by a shorter placeholder can change
line wrapping and cursor positions compared with what a user sees. That trade
is intentional.

Limits: the mode tracker covers only the modes listed above, so a new mode needs
an entry in `TRACKED_MODES`. pyte does not switch alternate-screen buffers, so
ordering between the idle screen and the relaunched client is asserted on raw
byte order, not on a snapshot.

## Fixtures

`tests/fake-bin/<agent>-<shape>` is a fixture's identity: `codex-0.162.1` and
`codex-0.166.0` emulate those Codex wire shapes, `omp-snapshot-v1` the OMP
snapshot protocol, `pi-1.5.2` the Pi snapshot protocol, `opencode-1.19.6` and
`opencode-2.4.6` the OpenCode 1 and OpenCode 2 TUI-plugin snapshot protocols,
and `claude-2.1.311` the Claude Code hook payloads and Ctrl-C behavior.

Codex fixtures also model the TUI's terminal behavior. `codex-0.162.1` closes
on a second Ctrl-C and never queries the terminal. `codex-0.166.0` detaches on
the first Ctrl-C, asks the terminal for its device attributes, and closes even
when the shutdown request was revoked; `FAKE_INTERRUPT_EXIT` makes it die from
SIGINT instead, as when the request lands after the TUI restores cooked mode.
Tests stage each agent's latest shape; `fixtures.launch_env(shapes=...)` pins
an older one, which is how `codex-0.162.1` stays covered. The golden header
records the staged shape, so a new fixture forces a reviewed golden diff.
OpenCode tests pin their major explicitly: v1 scenarios use `1.19.6` and v2
scenarios use `2.4.6`, so a new scenario that forgets to pin silently runs the
newest shape.
The directory is the support policy — what is present is what is supported and
what the gate runs; there is no separate pins list. A version that is
wire-identical to a present shape adds no file: keep shapes, not versions.
Every fixture name must parse as `<agent>-<shape>`; a malformed, missing,
or non-file agent entry is a suite error before any test runs.
`tests/fake-bin/cmatrix` is a bare-name shellsaver program exempt from that
rule; `FAKE_CMATRIX_MODE` defaults to `draw` and selects `draw` (keeps drawing
through SIGWINCH), `draw-isig` (re-enables ISIG after startup), `resize-exit`
(exits 0 on SIGWINCH), or `fail` (exits 1 without drawing).

The `rmatrix` scenarios run the real release binary's embedded shellsaver
(`pisolino __shellsaver rmatrix`), so they have no fixture and no golden screen;
they assert on markers and terminal state instead.

`tests/fake-app-server/codex` is not a protocol shape: it stands in for
`codex app-server --listen …`. `tests/profile_server.rs` pins the owned
per-profile server — one start per driver, reused across prepare cycles for the
same profile, and its process group and socket directory gone on drop — and the
`-p` PTY scenario proves the client reaches its session through that server.

The harness never runs the fixtures directly. For each test it copies each
agent's highest present shape (its "latest") into a temporary bin directory
under the bare names `codex`, `omp`, `claude`, `pi`, and `opencode`, then
prepends that directory to `PATH`.
`latest` is derived, never checked in, so it cannot go stale. Shape order
compares each dot-separated segment numerically when it is all digits, and
labels sort before numeric releases. Staged copies still import the shared
helper `tests/ws.py`; the harness exposes the tests
directory through `PYTHONPATH` for that.

The `cmatrix` scenarios prepend a directory holding a symlink to
`tests/fake-bin/cmatrix`; the not-ready scenario instead builds a `PATH`
without it.

Adding a shape is purely additive: copy the closest fixture to `<agent>-X.Y.Z`,
adjust its protocol messages and argv surface to the real release, and it
becomes `latest` automatically — old shapes stay supported. Dropping a shape is
a separate release decision (version bump, release notes): `git rm` the fixture,
run `--update-golden`, review the diff, and commit. One focused PR per new
shape.

A release that is wire-identical to a present shape needs no new fixture, but
"do nothing" requires evidence: capture the real new version's wire traffic,
confirm it matches a present shape's capture, and use `tests/live_codex.py` as
the tiebreaker when the diff is ambiguous. A changelog that does not mention
protocol changes is not evidence. Replaying a recorded corpus to automate that
comparison is deferred research.

## Memory harness

Run the default scenario:

```zsh
python3 tests/memory_harness.py
```

Run one extra scenario per command; these are alternatives, not a sequence:

```zsh
python3 tests/memory_harness.py --repeat 2 --fragmented --stall
```

```zsh
python3 tests/memory_harness.py --resume --history --command-output --attachments --reorder
```

```zsh
python3 tests/memory_harness.py --cycles 2
```

| Option | Meaning |
| --- | --- |
| `--repeat N` | Catalog messages sent per client lifecycle (default 1). |
| `--cycles N` | Hibernate-and-wake cycles; `0` keeps the one-shot default. |
| `--fragmented` | Fragment catalogs and interleave ping frames. |
| `--stall` | Pause client reads while a second catalog is sent. |
| `--resume` | Exercise the resume path. |
| `--history` | Include a large resumed session history. |
| `--command-output` | Include large command completion output. |
| `--attachments` | Send initial attachment fields and verify permissions. |
| `--reorder` | Send the initial request with arbitrary field ordering. |

Target: at most 5 MB settled RSS after a large protocol payload finishes and
pending output drains. Memory is read from Linux `/proc` in decimal MB
(1 MB = 1,000,000 bytes) and excludes Codex child processes. A transient peak
can still match a legitimate buffered payload.

## Live Codex tests

**STOP: this creates a real session and sends model requests.** It does not
accept folder-trust prompts automatically.

```zsh
python3 tests/live_codex.py
```

The test sends one minimal turn using `gpt-5.6-luna` and always enables state-only
diagnostics to track the session ID.

Verify an already saved test session without another model request:

```zsh
# EDIT: session ID printed by the previous run
python3 tests/live_codex.py --resume SESSION_ID
```

Options:

| Option | Effect |
| --- | --- |
| `--cwd /already/trusted/directory` | Run against a trusted directory other than the current one. |
| `--turn` | Request another minimal turn. |
| `--shellsaver` | Exercise the real Shellsaver wake path. |
| `--minutes .05` | Use a three-second idle timer for a saved-session test. |

`PISOLINO_DEBUG=<file>` enables the same diagnostics for a live helper run;
the file target keeps them out of an interactive client's fullscreen TUI.

## Live Claude test

**STOP: this creates a real Claude Code session and sends model requests.**
It is never part of `scripts/verify.sh` and does not answer Claude's own trust
prompt.

```zsh
python3 tests/live_claude.py --cwd /already/trusted/directory
```

It sends one minimal turn with `--model haiku`, asserts that a non-empty
transcript exists at the first idle state, waits for hibernation, then wakes the
exact session and checks the resume hint. `--minutes` (default `.4`) sets the
idle timer.

`--interrupt` sends a long prompt, presses Esc, and asserts that the turn stays
`Busy` with hibernation blocked for 95 seconds: Claude Code 2.1.311 fires no
hook on an interrupt. `--clear` asserts `Unknown` with
`completed=false` and no identity after `/clear`, then that no later event
restores saved history. The flags are independent: with both, the test checks
the interrupt first, completes a fresh turn, and then runs `/clear`. Every
post-action assertion only accepts diagnostics printed after the action;
`tests/live_claude.py` writes diagnostics to a temporary file through
`PISOLINO_DEBUG` and deletes it afterwards.
