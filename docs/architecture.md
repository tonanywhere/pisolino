# Add support for another agent

Terminal handling, idle timing, Shellsaver, and wake behavior are shared. Agent
differences live in `src/adapter/mod.rs` behind two traits:

- `AgentDriver` — launch, passthrough, and service behavior.
- `AgentRuntime` — one implementation per agent for state observation, session
  selection, shutdown, and the exact resume arguments. The shutdown contract is
  `request_shutdown`, `shutdown_status`, `shutdown_poll`, and `cancel_shutdown`:
  the runtime reports a `ShutdownStatus` and advances its own protocol; the
  supervisor never sees agent-specific handshake steps.

Existing implementations: `src/adapter/codex.rs`, `src/adapter/omp.rs`, and
`src/adapter/claude.rs`.

## Steps

1. Read `src/adapter/mod.rs` and one existing adapter end to end.
2. Implement `AgentDriver` for how the agent starts, exposes its server, and
   exits.
3. Implement `AgentRuntime` for state observation, session selection, the
   shutdown contract (including the input that triggers exit), and the exact
   resume arguments.
4. Register the driver in `driver()`, next to the existing entries.
5. Add a transport implementation if the agent uses a different event
   transport; see `src/transport.rs`.

## What stays shared

- `src/terminal.rs` — terminal control and restoration.
- `src/lifecycle.rs` — idle timing and hibernation state (`Hibernation`: input
  queue, wake input, reported shutdown status).
- `src/supervisor.rs` — event loop.
- Idle timing, Shellsaver, and wake behavior.

Hibernation safety is a shared contract: an adapter that reports unknown state
blocks hibernation. Keep that conservative unless the new agent proves
otherwise.
