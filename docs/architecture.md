# Add support for another agent

Terminal handling, idle timing, Shellsaver, and wake behavior are shared. Agent
differences live behind two traits in `src/adapter/mod.rs`:

- `AgentDriver` — launch and service behavior.
- `AgentAdapter` — state, session selection, exit input, and resume arguments.

Existing implementations: `src/adapter/codex.rs`, `src/adapter/omp.rs`, and
`src/adapter/claude.rs`.

## Steps

1. Read `src/adapter/mod.rs` and one existing adapter end to end.
2. Implement `AgentDriver` for how the agent starts, exposes its server, and
   exits.
3. Implement `AgentAdapter` for state observation, session selection, the input
   that triggers exit, and the exact resume arguments.
4. Register the driver in the adapter factory, next to the existing entries.
5. Add a transport implementation if the agent uses a different event
   transport; see `src/transport.rs`.

## What stays shared

- `src/terminal.rs` — terminal control and restoration.
- `src/lifecycle.rs` — hibernation decisions.
- `src/supervisor.rs` — event loop.
- Idle timing, Shellsaver, and wake behavior.

Hibernation safety is a shared contract: an adapter that reports unknown state
blocks hibernation. Keep that conservative unless the new agent proves
otherwise.
