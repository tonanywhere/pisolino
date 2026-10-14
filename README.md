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
startup. It wraps the `codex` command: interactive launches are supervised, and
non-interactive commands such as `codex login` and `codex --version` pass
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
command if it is not already running. The driver reads the effective configuration
and forwards its selected named permission profile explicitly. An explicit `-s`
sandbox option takes precedence. No configuration file is edited.

Codex connects through its explicit remote transport, even though the server is
local. That mode differs from normal local-daemon mode for some configuration
features. The first version accepts interactive launches, explicit `resume`,
`-C`, `-m`, `-s`, `-a`, `--no-alt-screen`, `--approve-for-me`, and individual
`-i` attachments. Initial prompts and attachments are not replayed on wake.
Custom profiles, `-c`, worktrees, additional workspace roots, externally supplied
remote targets, ambiguous launch forms, and noninteractive subcommands are
rejected. This prevents silently ignoring launch settings that need more
compatibility work. A configuration preflight also rejects multiple explicit
workspace roots. Named permission profiles are preserved through their profile
IDs, so the server applies their filesystem and network settings.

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
