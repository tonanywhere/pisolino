# pisolino

Close an idle Codex terminal client and resume its saved conversation with a
keypress. One small Rust supervisor stays alive per managed terminal session.
Codex's shared server remains running.

## Try it

From the `pisolino/` repository root:

```zsh
cargo build --release --manifest-path Cargo.toml
source "$PWD/pisolino.plugin.zsh"
PISOLINO_MINUTES=15
PISOLINO_SHELLSAVER=false
codex
```

To use the downloaded Shellsaver implementation:

```zsh
PISOLINO_SHELLSAVER=true
PISOLINO_SHELLSAVER_ROOT="$PWD/../ohmyzsh"
PISOLINO_SCENE=aquarium
codex
```

The supervisor waits until Codex is idle and the conversation is saved. After
the configured period without keyboard input, it requests a normal client exit.
A keypress resumes the exact session ID. The wake key is consumed. Ctrl-C at
the idle screen exits the supervisor. Unsent text may be discarded.

**A new empty conversation cannot hibernate until its first turn is saved.**
Codex assigns an ID before it can resume that conversation. The supervisor
keeps the client open until it sees a completed turn or an existing saved
conversation. It does not submit a prompt on your behalf.

## Oh My Zsh installation

Build the release binary first. Link this directory into your custom plugins
directory, using its absolute path:

```zsh
ln -s /absolute/path/to/pisolino "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

Add `pisolino` to the existing `plugins=(...)` list in `.zshrc`. Start a new
shell. The plugin does not compile software or start a supervisor during shell
startup. It wraps the `codex` command: interactive launches are supervised,
including bare `codex resume`. For bare `resume`, the picker stays supervised
until you select a saved session; hibernation and wake then target that exact
session ID.
Non-interactive commands such as `codex login` and `codex --version` pass
through to the real `codex` unchanged.

## Settings

| Variable | Default | Meaning |
| --- | --- | --- |
| `PISOLINO_MINUTES` | `15` | Idle duration in minutes; zero disables hibernation. Fractions work for testing. |
| `PISOLINO_SHELLSAVER` | `true` | Use Shellsaver; `no`, `No`, `false`, `FALSE`, or `0` uses a static idle message. |
| `PISOLINO_SCENE` | `aquarium` | `aquarium`, `logo`, `hermit`, or `party`. |
| `PISOLINO_SHELLSAVER_ROOT` | `$ZSH` | Oh My Zsh directory containing `tools/shellsaver.zsh`. |
| `PISOLINO_BIN` | Installed plugin's `target/release/pisolino` | Optional helper executable override. |
| `PISOLINO_DEBUG` | Unset | Print state diagnostics when set, even to `0`; unset to disable. Export it for the helper. |

Missing or failed Shellsaver falls back to the static message. Settings apply
when a managed session starts. Nothing edits your shell or Codex configuration.

Examples:

```zsh
codex -m gpt-5.6-luna
codex -C /path/to/project
codex resume
codex resume SESSION_ID
```

## Compatibility and limits

Verified on Linux with Zsh 5.9 and Codex CLI/shared server 0.162.1. Rust is needed
to build; the installed executable needs no Rust runtime or Python interpreter.
The optional Shellsaver needs Zsh and its normal terminal capabilities.

The Codex driver uses a private local WebSocket proxy to observe the structured
messages between the TUI and the shared server. Protocol payloads are not logged
or retained as terminal history. The proxy directory is private to your user and
is removed on normal cleanup. The server starts through Codex's normal daemon
command if it is not already running. The driver reads the effective
configuration and forwards its selected named permission profile when no
explicit permission or sandbox setting was requested. Inline `-s/--sandbox`,
`-p/--profile`, and permission-related `-c/--config` overrides remain under
Codex's control; Pisolino never replaces them with a cwd default. No
configuration file is edited.

Codex connects through its explicit remote transport, even though the server is
local. That mode differs from normal local-daemon mode for some configuration
features. The first version accepts interactive launches, including `-C`,
attached `-C/path`, `-m`, `-s`, `-a`, `--no-alt-screen`, `--approve-for-me`, and
`-i/--image` attachments (each image option consumes its variadic image values).
Bare `resume` stays supervised through Codex's picker until a saved session is
selected. The proxy accepts the new TUI connection after the picker closes its
connection, rebuilding observed state before hibernation is allowed. Hibernation
and wake use the selected exact session ID.
Commands in `NON_INTERACTIVE` (including `exec`/`e` and `apply`/`a`) are passed
directly to Codex without supervision. Help/version flags are also passed
directly when they occur after positional prompts or targets, including
`hello --help`, `resume SESSION PROMPT --help`, `fork -h`, and the single-dash
`-help`/`-version` forms. Picker-only
booleans supported by the installed `resume`/`fork` help (`--all`, `--last`,
and `resume --include-non-interactive`) are recognized for help forwarding but
are not replayed when wake already has an exact session ID; known option
values, variadic image values, unknown/malformed options, and tokens after
Codex's own `--` are not mistaken for help. `fork` without help remains
supervised. Pisolino's own help is recognized only before the `--` agent
delimiter; Codex arguments after that delimiter, including a literal prompt
after Codex's own `--`, remain Codex input. All other invocations are
supervised instead of being rejected for unknown options, missing values,
custom profiles, `-c`, or worktrees. Codex remains responsible for validating
those arguments. Pisolino still owns the local remote transport and resume
reconstruction.
Multiple workspace roots no longer block launch; configuration metadata and
the schema-shaped nullable `Thread.environments` array preserve ambiguity from
each `ThreadEnvironment.runtimeWorkspaceRoots`, even when a later response
omits, nulls, empties, or reduces those fields, so the adapter reports unknown
state and will not hibernate. Multiple selected environments remain
conservative when their contexts or roots differ or are not knowable.
Named permission profiles are preserved through their
profile IDs, so the server applies their filesystem and network settings.

Active turns, approvals, input requests, observed descendant work, and running
commands prevent hibernation. Unknown state also prevents it. Side chats and
subagent navigation disable automatic hibernation when root selection becomes
ambiguous. If a background command's exit is not observable, the supervisor
keeps the client open. Existing running clients are not adopted. Terminal focus
and terminal reconnection are outside the first version.

Hidden feature threads, such as title generation, block hibernation while they
work. They do not replace the saved conversation or inherit broader permissions.
Codex's normal folder-trust prompt still applies. Complete it yourself before
using a new directory; this plugin does not change trust settings.

The supervisor exits after deliberate client exit or unexpected failure. A failed
graceful exit does not trigger an automatic restart. Error cleanup closes only
the owned TUI process group and restores the terminal where possible; the
shared server is never stopped. SIGKILL cannot run terminal cleanup.

## Extending it

`src/adapter/mod.rs` defines `AgentDriver` for launch/service behavior and
`AgentAdapter` for state, session selection, exit input, and resume arguments.
`src/adapter/codex.rs` contains the Codex-specific commands and protocol rules.
Register another driver in the factory and add its state adapter. An agent with
a different event transport also needs a transport implementation. Terminal
handling, idle timing, Shellsaver, and wake behavior remain common.

## Verification

The development agent runs the local CI entry point in its active worktree:

```sh
sh scripts/verify.sh
```

This checks the current files, including uncommitted edits, and requires the
stable package version to match the root package in `Cargo.lock`. It does not
require a version increase. It runs the verification-tool regressions,
formatting, Clippy, Rust tests, release build, Zsh checks, and fake Codex PTY
tests. It requires Python 3.11+, Rust/Cargo, Zsh, and the Shellsaver checkout
below. Cargo runs offline with a locked dependency graph: provision the Rust
toolchain and dependency cache beforehand. Missing dependencies fail rather
than download. It stops at the first failure and never runs live Codex tests.

Before integrating a local branch, the orchestrator runs this from a **clean
target worktree**, normally `main`:

```sh
sh scripts/verify.sh --merge feature/example
```

The script pins target HEAD and the local source branch to exact commit IDs,
constructs their merge in a disposable local clone, and runs checks on the
combined tree. Only committed source changes are included. The check list and
version policy come from the invoking checkout. The temporary clone is removed
on normal success, failure, or keyboard interruption; neither original branch,
index, nor worktree registry is changed. No actual integration is performed.
Like any build/test command, this executes candidate code; it is not a sandbox
for untrusted branches.

Integration requires the resulting stable version to exceed target HEAD and
match `Cargo.lock`. For documentation, tests, tooling, and behavior-preserving
refactors, use:

```sh
sh scripts/verify.sh --merge tooling/example --bump none
```

This requires the version to remain unchanged relative to target HEAD; explain
the exemption in the handoff. `--bump` is only valid with `--merge`. The old
`--base` argument is no longer needed or accepted.

Integrate **one branch at a time**. Resolve conflicts or stale/colliding versions
in the candidate branch, then rerun verification. The integrator owns final
version allocation: patch for compatible fixes, minor for compatible features;
consult the maintainer about breaking changes. The gate validates ordering, not
whether a bump's size matches the change's semantics, and never edits versions
for you. After success, integrate only the printed target/source commit pair;
rerun if either changes. This catches parallel tasks selecting the same next
version after the first task lands.

Individual checks:

```sh
cargo test --manifest-path Cargo.toml
cargo clippy --manifest-path Cargo.toml --all-targets -- -D warnings
cargo fmt --manifest-path Cargo.toml --check
zsh -n pisolino.plugin.zsh
zsh tests/plugin.zsh
python3 tests/pty_harness.py
```

Python is used only by the integration-test fixtures. They use the standard
library and a fake Codex service. Shellsaver tests require an Oh My Zsh checkout
containing `tools/shellsaver.zsh`; it is not vendored in this repository.
The verification scripts use `PISOLINO_SHELLSAVER_ROOT` or `ZSH` when set.
Otherwise, they check `../ohmyzsh/`, then `~/.oh-my-zsh/`. To use another checkout:

```sh
PISOLINO_SHELLSAVER_ROOT=/path/to/ohmyzsh python3 tests/pty_harness.py
```

Run commands from the repository root. Build the release binary before running
the Python verification scripts with `cargo build --release`.

After a large protocol payload finishes and pending output drains, the release
supervisor is measured in decimal MB (1 MB = 1,000,000 bytes) from Linux `/proc`.
The sustained target is at most 5 MB settled RSS; transient peak can still match a
legitimate buffered payload. Details and matched sample numbers are in
[docs/verification/2026-10-14-memory-performance-audit.md](docs/verification/2026-10-14-memory-performance-audit.md).

Release memory harness (fake daemon/client; no live model calls):

```sh
cargo build --release
python3 tests/memory_harness.py
python3 tests/memory_harness.py --repeat 2 --fragmented --stall
python3 tests/memory_harness.py --resume --history --command-output --attachments --reorder
python3 tests/memory_harness.py --cycles 2
```

| Option | Meaning |
| --- | --- |
| `--repeat N` | Catalog messages sent per client lifecycle (default 1). |
| `--cycles N` | Workload/hibernate cycles; `0` keeps the one-shot default. |
| `--fragmented` | Fragment catalogs and interleave ping frames. |
| `--stall` | Pause client reads while a second catalog is sent. |
| `--resume` | Exercise the resume path. |
| `--history` | Include a large resumed thread history. |
| `--command-output` | Include large command completion output. |
| `--attachments` | Send initial attachment fields and verify permissions. |
| `--reorder` | Send the initial request with arbitrary field ordering. |


Live verification is explicit. This command creates a test conversation and
sends one minimal turn using `gpt-5.6-luna`:

```sh
python3 tests/live_codex.py
```

To verify an already saved test conversation without another model request:

```sh
python3 tests/live_codex.py --resume SESSION_ID
```

Use `--cwd /already/trusted/directory` when the test's current directory is not
trusted. The test does not accept folder-trust prompts automatically.

The live test always enables state-only diagnostics to track the session ID;
`--turn` requests another minimal turn. `--shellsaver` tests the real Shellsaver
wake path; `--minutes .05` uses a three-second idle timer for a saved-session
test. `PISOLINO_DEBUG=1` enables the same diagnostics for a manual helper run.
The [verification report](docs/verification/pisolino.md) records actual
memory and CPU observations rather than an assumed footprint.
