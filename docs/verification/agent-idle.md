# Agent Idle verification

Date: 2026-10-13. Platform: Linux x86_64. Codex CLI/shared server: 0.162.1.
Zsh: 5.9. Rust: 1.93.1. Release executable after wake fix: 672,544 bytes.

## Outcome

The plugin closes only its idle Codex terminal client, keeps the shared server
running, and resumes the exact saved conversation after a consumed keypress.
One single-threaded Rust supervisor remains per managed terminal.
The downloaded Oh My Zsh checkout and global configuration were not edited.

## Protocol and configuration evidence

Local CLI help confirms explicit `resume SESSION_ID`, `-C`, and
`--remote unix://PATH`. The normal daemon uses
`$CODEX_HOME/app-server-control/app-server-control.sock`, with a WebSocket
handshake at `/rpc`. The same shared server process remained alive through the
tests. No private server or `--no-daemon` mode was used.

Generated both ordinary and experimental schemas with:

```sh
codex app-server generate-json-schema --out /tmp/UNIQUE/schemas
codex app-server generate-json-schema --experimental --out /tmp/UNIQUE/experimental
```

The inspection used a uniquely allocated temporary directory.
Schemas establish thread selection, runtime status, turn notifications,
server requests, command results, and descendant-thread fields. Experimental
schemas are necessary for named permissions and runtime workspace roots.

The local effective configuration selects `workspace_write` with network
access enabled. Initial explicit-remote tests lost that profile and disabled
network access. The adapter now explicitly forwards the effective profile ID.
The real server subsequently reported `activePermissionProfile.id =
workspace_write`, `sandbox.networkAccess = true`, and one runtime workspace root.
The server resolves the named profile's separate filesystem rules. This is not
a claim that arbitrary CLI overrides or every permission configuration works.

Codex creates hidden ephemeral threads for title generation. They are tracked
as work, not as selected conversations. Their restricted permission choices
are not replaced by the root profile. A real new-conversation test exercised
this path. Empty new conversations remain open until saved; an ID alone does
not establish that resume will work.

No protocol payloads are written to disk by the plugin. Optional diagnostics
contain state, IDs, counts, and effective permission metadata, not prompts.

## Automated verification

Commands below run from the repository root. Shellsaver tests require the
separate Oh My Zsh checkout at `../ohmyzsh/`. Example paths and session IDs are
placeholders; machine-specific identifiers were removed for publication.

All commands passed against the final code:

```sh
cargo build --release --manifest-path Cargo.toml
cargo test --manifest-path Cargo.toml
cargo fmt --manifest-path Cargo.toml --check
cargo clippy --manifest-path Cargo.toml --all-targets -- -D warnings
zsh -n agent-idle.plugin.zsh
zsh tests/plugin.zsh
python3 tests/pty_harness.py
```

Results after the wake fix: 20 Rust tests, 15 PTY integration tests, and passing
Zsh assertions.
Coverage includes input/timer behavior, busy turns, pending approvals, observed
descendants, commands without exit results, unrelated notifications, exact-ID
selection, hidden title threads, literal arguments, zero timer, large output,
resize, repeated cycles, draft discard, two supervisors, failed resume, graceful
exit timeout, terminal disconnect, external signal cleanup, permissions, missing
Shellsaver, and real Shellsaver wake/cancellation.

Selection changes and complex work states have fixture coverage. They were not
all exercised against real model-driven tasks. Forced termination is error
cleanup only; it never counts as successful hibernation.

## Live round trip

```sh
python3 tests/live_codex.py --debug \
  --cwd /path/to/trusted/project
```

The test used an already trusted directory. An initial run from the untrusted
plugin directory correctly stopped at Codex's folder-trust prompt. The harness
does not accept that prompt or edit trust settings.

The successful run created its own conversation and sent one minimal turn:
`Reply with exactly OK. Do not inspect files or use tools.` Model:
`gpt-5.6-luna`. Earlier diagnostic attempts also created test conversations;
the verification was not entirely free of model calls. Existing user
conversations were not used as test targets.

The configured timer was 0.4 minutes (24 seconds). Conversation
`TEST_SESSION_ID_1` completed its turn and hidden title task,
hibernated, resumed that same ID, and hibernated again. Both hibernations had
zero child processes, one thread, and five open descriptors. Terminal settings
were restored after Ctrl-C at the idle screen. Initial prompts were not replayed.

A final check against the final executable resumed that same saved conversation
without a new model request and passed two more idle/wake cycles. Static
hibernation measured RSS/PSS 3,864/2,115 KiB, then 3,836/2,087 KiB. Both snapshots
had one thread, five descriptors, and no children; idle CPU was zero ticks over
two seconds. Configuration preflight uses the current resume directory on each
wake, not the initial launch directory.

Normal automatic exit sends Ctrl-C every 250 ms for up to five seconds.
Empty-composer and draft-composer checks establish normal exit without
submitting the draft. The adapter uses protocol state, not terminal silence.

## Resource measurements

Measurements use `/proc/PID/smaps_rollup` and `/proc/PID/stat`. Values are KiB.
PSS apportions shared pages; summed RSS is not total physical memory. CPU
intervals are two seconds; this host reports 100 clock ticks per second.

The live single-session static screen measured RSS 3,880 and PSS 2,131.
After the second cycle it measured RSS 3,856 and PSS 2,106. Both snapshots had
one thread and five descriptors. Idle CPU increased by zero ticks over two
seconds. These are observations, not a fixed memory or CPU guarantee.

At startup, the same run sampled its Node launcher at RSS 48,048 / PSS 15,624
and its native Codex client at RSS 109,732 / PSS 46,904. Together those snapshots
were about 61 MiB PSS. Both processes disappeared during hibernation. The shared
server was retained. These startup samples are not a controlled steady-state
before/after measurement, and do not establish total system-wide RAM reclaimed.

Additional release-build concurrent and Shellsaver results:

| Configuration | Supervisor RSS | Supervisor PSS | Additional persistent process PSS | Combined PSS |
| --- | ---: | ---: | ---: | ---: |
| Two static idle screens | 3,956 + 3,844 | 1,808 + 1,699 | 0 | 3,507 |
| One aquarium Shellsaver | 3,836 | 2,086 | Zsh: 781 | 2,867 |

Each static supervisor had one thread, five descriptors, no children, and zero
CPU ticks over two seconds. The Shellsaver supervisor also had zero CPU ticks;
its Zsh child had five ticks over two seconds (about 2.5% of one core). Zsh RSS
was 4,440 KiB. Shellsaver briefly runs `stty` for size checks; those transient
children were not captured in the memory total. Animation overhead depends on
scene and terminal size. The static idle screen is the lower-CPU option.

Commands used the saved test conversations explicitly:

```sh
python3 tests/resource_bench.py \
  --cwd /path/to/trusted/project \
  --sessions TEST_SESSION_ID_1 TEST_SESSION_ID_2
python3 tests/resource_bench.py \
  --cwd /path/to/trusted/project \
  --sessions TEST_SESSION_ID_1 --shellsaver
```

The reported benchmark runs resume explicit saved test conversations and send no new
model request. A Shellsaver snapshot includes its transient descendants where
they can be sampled; the CPU figure for Shellsaver measures its persistent Zsh
process only.

## Shellsaver wake interruption fix

A user reported `IO error: Interrupted system call (os error 4)` after a wake
keypress. The initial suite did not cover a signal interrupting the blocking
WebSocket configuration read during resume.

A deterministic regression delayed the resume configuration response and sent
SIGCHLD after Shellsaver exited. The old executable failed with that same error.
The fixed executable passed the regression and the full test suite.

Socket I/O now retries EINTR below WebSocket framing, on both proxy connections
and the configuration connection. This preserves partial frames and does not
resend queued protocol requests. Nonblocking accept also treats interruption as
transient. Timeouts and other I/O errors remain errors. The fix adds no threads
or background processes.

Real Shellsaver verification passed using a saved test conversation with no
new model request:

```sh
python3 tests/live_codex.py \
  --resume TEST_SESSION_ID_1 \
  --cwd /path/to/trusted/project --shellsaver --minutes .05
```

The real aquarium screen woke on a keypress and resumed the exact ID. It then
hibernated again; Ctrl-C restored the terminal and exited. The supervisor used
one thread and five descriptors during each Shellsaver screen. No Codex client
child remained; only the owned Shellsaver Zsh process remained. Supervisor
RSS/PSS snapshots were 3,876/1,735 and 3,840/1,800 KiB. No user configuration or
existing user conversation was changed for this verification.

## Limits

Linux and Codex 0.162.1 are the tested combination. macOS and other Codex versions
are not verified. New empty sessions cannot hibernate before saved history.
Custom CLI profiles, `-c`, worktrees, added workspace roots, and
noninteractive commands are rejected. A `--remote` target in a Codex
disconnect hint is stripped; the session resumes from the shared server.
Folder trust remains the
user's normal Codex decision. Focus wake and adopting existing clients are not
implemented. SIGKILL cannot run terminal cleanup.

Implementation is complete in this workspace. Installation and shell startup
configuration remain explicit user actions.

## Source references

- Installed CLI help and generated schemas are the version-specific contract.
- [Codex app-server documentation](https://learn.chatgpt.com/docs/app-server)
- [Codex CLI reference](https://learn.chatgpt.com/docs/cli/reference)
- [Codex source](https://github.com/openai/codex), especially
  `codex-rs/tui/src/app/thread_title.rs`,
  `codex-rs/tui/src/temporary_structured_request.rs`, and app-server transport.
- Downloaded `ohmyzsh/tools/shellsaver.zsh` provides the real screensaver tested.
