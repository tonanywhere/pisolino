# Retry interrupted I/O below WebSocket framing

The Codex proxy can see `EINTR` on any socket read or write while a signal is
handled. Retrying at the stream adapter, before tungstenite frames a message, is
safe because no part of the message has been queued yet; retrying `send()` after
an interruption could enqueue the same message twice. `InterruptSafe` therefore
wraps the Unix sockets and the WebSocket layer never sees a transient interrupt.

Reversing this means every caller of `send()` gains a duplicate-delivery hazard,
which is silent on a protocol where a duplicated request looks like a retry.
