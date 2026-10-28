# Compatibility and limits

## Verified environment

- Linux, Zsh 5.9.
- Codex CLI and shared server shapes covered by the fixtures in
  `tests/fake-bin/`.
- OMP.
- Rust is needed to build. The installed executable needs no Rust runtime and
  no Python interpreter.
- The optional Shellsaver needs Zsh and its normal terminal capabilities.

## Codex command handling

Interactive launches are supervised, including `-C`, attached `-C/path`, `-m`,
`-s`, `-a`, `--no-alt-screen`, `--approve-for-me`, and `-i/--image`
attachments. Each image option consumes its variadic image values.

Commands in `NON_INTERACTIVE`, including `exec`/`e` and `apply`/`a`, run
directly without supervision. `codex login` and `codex --version` (and the OMP
equivalents) run the real agent directly without a PTY, preserving stdin,
stdout, stderr, arguments, and exit status.

Help and version flags pass directly when they follow positional prompts or
targets, for example `hello --help`, `resume SESSION PROMPT --help`, `fork -h`,
and the single-dash `-help`/`-version` forms. Picker-only booleans that the
installed `resume`/`fork` help documents (`--all`, `--last`,
`resume --include-non-interactive`) are recognized for help forwarding but are
not replayed when wake already has an exact session ID. Known option values,
variadic image values, unknown or malformed options, and tokens after Codex's
own `--` are not mistaken for help. `fork` without help stays supervised.

Pisolino's own help is recognized only before the `--` agent delimiter. Codex
arguments after that delimiter, including a literal prompt after Codex's own
`--`, remain Codex input.

Every other invocation is supervised rather than rejected for unknown options,
missing values, custom profiles, `-c`, or worktrees. Codex still validates those
arguments.

Bare `resume` stays supervised through Codex's startup picker until a saved
session is selected. For that picker, the proxy accepts the new TUI connection
after the picker closes its connection, rebuilding observed state before
hibernation is allowed.

The in-TUI `/resume` picker opens a second connection while the main session
stays connected. The proxy keeps listening while a session is connected and
observes both connections together; the picker's connection can close without
resetting the main session's observed state. Losing the connection that
confirmed the resume target marks the session unknown until another connection
confirms a target.

Observed state is rebuilt only when a new connection arrives with no other
connection active. Only a failure to establish or service the sole connection
ends the session; failures on additional connections are dropped. Additional
connections are accepted one per pump, and each handshake runs off the
supervisor's event loop so terminal input and output keep flowing while it
completes. A stalled handshake is time-bounded (1 s downstream plus 2 s
upstream) and dropped; the sole connection gets 2 s plus 2 s. If every
connection fails in the same pump, the session also ends, unless another
connection closed cleanly in that pump. Listener-level errors end the session
even when other connections are active.

## Codex transport and configuration

The Codex driver uses a private local WebSocket proxy to observe the structured
messages between the TUI and the shared server. Protocol payloads are not
logged or retained as terminal history. The proxy directory is private to your
user and is removed on normal cleanup. If the server is not already running,
the driver starts it through Codex's normal daemon command.

Codex connects through its explicit remote transport even though the server is
local. That mode differs from normal local-daemon mode for some configuration
features.

The driver reads the effective configuration and forwards its selected named
permission profile when you requested no explicit permission or sandbox
setting. Inline `-s/--sandbox`, `-p/--profile`, and permission-related
`-c/--config` overrides remain under Codex's control; Pisolino never replaces
them with a cwd default. Named permission profiles are preserved through their
profile IDs, so the server applies their filesystem and network settings. No
configuration file is edited.

## Workspace roots

Multiple workspace roots do not block launch. Configuration metadata and the
schema-shaped nullable `Thread.environments` array preserve ambiguity from each
`ThreadEnvironment.runtimeWorkspaceRoots`, even when a later response omits,
nulls, empties, or reduces those fields. The adapter then reports unknown state
and will not hibernate. Multiple selected environments stay conservative when
their contexts or roots differ or cannot be known.

Reconnects reset observed workspace-root state to the launch configuration, so
one earlier multi-root observation does not permanently disable hibernation
after a single-root reconnect.

## Hibernation blockers

The supervisor keeps the client open while any of these is true:

- An active turn, approval, input request, or running command exists.
- Observed descendant work is running.
- Background work, subagents, queued messages, or pending result delivery
  (OMP) are outstanding.
- State is unknown.
- Side chats or subagent navigation make root selection ambiguous, which
  disables automatic hibernation.
- A background command's exit is not observable.
- A hidden feature thread, such as title generation, is working. Such threads
  do not replace the saved conversation or inherit broader permissions.

Existing running clients are not adopted. Terminal focus and terminal
reconnection are outside this version.

## Process and terminal behavior

- The supervisor exits after a deliberate client exit or an unexpected
  failure. A failed graceful exit does not trigger an automatic restart.
- Error cleanup closes only the owned TUI process group and restores the
  terminal where possible. The shared server is never stopped.
- SIGKILL cannot run terminal cleanup.
- Codex's normal folder-trust prompt still applies. Complete it yourself before
  using a new directory; this plugin does not change trust settings.

## OMP adapter

OMP's normal TUI remains in control. Pisolino loads its private lifecycle
extension alongside any user extension, using the compatible trusted-extension
flag when requested. It does not modify OMP's source, global settings, or user
configuration.

Hibernation requires a saved history file and a confirmed idle session; an
allocated session path alone is not enough.

Unknown long options with a separate following token, and built-in options
shadowed by a user extension (notably separate-token `--plan`), disable
automatic hibernation conservatively because their value arity cannot be
reconstructed safely. This includes separate-token values for loader options
such as `--hook`, `--extension`, and `--trusted-extension`: an extension may
register the same long name with boolean arity. Inline loader values remain
replayable when their upstream meaning is unambiguous. The original launch
arguments remain available to the running TUI, and safe known options are
retained for exact-session wake.

Running background work, subagents, queued messages, and pending result
delivery block hibernation until the work completes and its result is
delivered.

Accepted limits in this version: foreground `!` commands, foreground Python
execution, and hidden scheduled work are not complete blockers. Active turns and
unknown lifecycle state always block hibernation.
