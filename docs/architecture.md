# Add support for another agent

Terminal handling, idle timing, Shellsaver, and wake behavior are shared. Agent
differences live in `src/adapter/mod.rs` behind two traits:

- `AgentDriver` — `program`, `label`, `initial_args`, `launch` (all
  launch-time preparation), and `final_exit_hint`.
- `AgentRuntime` — one implementation per agent for state observation, session
  selection, shutdown, and the exact resume arguments. The shutdown contract is
  `request_shutdown`, `shutdown_status`, `shutdown_poll`, and `cancel_shutdown`:
  the runtime reports a `ShutdownStatus` and advances its own protocol; the
  supervisor never sees agent-specific handshake steps.

Existing implementations: `src/adapter/codex.rs`, `src/adapter/omp.rs`, and
`src/adapter/claude.rs`. OMP's driver (`omp.rs`) delegates to
`src/adapter/omp/`: `protocol.rs` (lifecycle records and decoder), `state.rs`
(identity and state), `runtime.rs` (runtime and shutdown), and `launch.rs`
(argument classification and launch auth). Claude's driver (`claude.rs`) does
the same under `src/adapter/claude/`: `relay.rs` (hook relay and settings),
`state.rs`, `runtime.rs`, and `launch.rs`.

Codex's driver (`codex.rs`) keeps its WebSocket-proxying runtime in
`src/adapter/codex_runtime.rs` and its JSON-RPC decoding in
`src/adapter/codex/protocol.rs`. An `AgentSpec` may set `helper` to register a
hidden subcommand that the binary runs instead of supervising (Claude's hook
relay).

## Steps

1. Read `src/adapter/mod.rs` and one existing adapter end to end.
2. Implement `AgentDriver` for how the agent starts, exposes its server, and
   exits.
3. Implement `AgentRuntime` for state observation, session selection, the
   shutdown contract (including the input that triggers exit), and the exact
   resume arguments.
4. Add an `AgentSpec` to `AGENTS` in `src/adapter/mod.rs`. Its `build` returns
   `Agent::Passthrough` for invocations to leave untouched, else
   `Agent::Supervised` with the driver.
5. Add a transport implementation if the agent uses a different event
   transport; see `src/transport.rs`.

## Supervisor internals

- The poll set is `stdin`, the client PTY, `stdout`, the signal pipe, then the
  runtime's descriptors; runtime `revents` are sliced from index 4.
- Terminal teardown runs after `Client` and the runtime are dropped: restore
  termios, reset emulator modes (alternate screen, mouse, focus, bracketed
  paste), clear the main screen, then either print the final hint or hand over
  to Shellsaver. The final hint is written without CSI 3J so scrollback
  survives, because native output may already have restored the alternate
  screen. Shellsaver gets SIGTERM plus a one-second grace to restore its
  alternate screen before SIGKILL.
- The Codex proxy rebuilds a WebSocket to release a large frame's buffers only
  when that socket has no pending write, no unfinished fragment, no uncertain
  read, and no unread frame, because rebuilding resets its parser.

## What stays shared

- `src/terminal.rs` — terminal control and restoration.
- `src/lifecycle.rs` — idle timing and hibernation state (`Hibernation`: input
  queue, wake input, reported shutdown status).
- `src/supervisor.rs` — event loop.
- `src/idle_screen.rs` — idle screen: Shellsaver and static wake behavior.

Hibernation safety is a shared contract: an adapter that reports unknown state
blocks hibernation. Keep that conservative unless the new agent proves
otherwise.
