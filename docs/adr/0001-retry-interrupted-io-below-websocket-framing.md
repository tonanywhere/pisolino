# Retry interrupted I/O below WebSocket framing

## Context

The Codex adapter's WebSocket proxy can see `EINTR` on any socket read or write
while a signal is handled.

## Decision

`InterruptSafe` wraps the Unix sockets and retries interrupted I/O there,
below tungstenite's framing, so the WebSocket layer never sees a transient
interrupt. At that level no part of a message has been queued yet, so a retry
cannot duplicate it.

## Consequences

Retrying `send()` instead could queue the same message twice. Moving the retry
up would give every `send()` caller that duplicate-delivery hazard, and a
duplicated message cannot be told apart from a deliberate resend.
