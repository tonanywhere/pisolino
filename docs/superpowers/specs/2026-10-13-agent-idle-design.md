# Agent idle plugin: Codex first

Status: implemented and verified on Linux with Codex 0.162.1.
See [verification results](../../verification/agent-idle.md).

## Purpose and scope

Release resources used by an idle terminal agent. Resume its saved conversation
after a keypress in the same terminal. Start with Codex and keep agent-specific
behavior in adapters. Integrate with the existing Oh My Zsh Shellsaver command.

The user approved keypress wake behavior, configurable minutes, optional
Shellsaver, Codex as the first agent, and support for adding other agents later.
Focus detection is deferred. Existing running sessions are not adopted.
The user approved keeping the shared Codex server and closing only its client.
Unsent text does not prevent hibernation and need not be preserved.
Use Rust and one independent supervisor per managed agent session. This is the
selected architecture for the first version.

## Architecture

Use three components:

- A Zsh plugin exposes `agent-idle codex [arguments...]` and configuration.
- One Rust supervisor per session owns its PTY, client process, timer, adapter
  state, terminal restoration, and optional Shellsaver. It directly forwards
  input, output, and resize events between the terminal and client.
- A Codex adapter owns launch arguments, structured state detection, session ID
  tracking, graceful exit, and resume arguments.

Keep this plugin beside `ohmyzsh/`. Treat the downloaded repository as reference
code. Installation is a documented, explicit step. Do not edit the user's shell
configuration automatically. The initial command is explicit; do not shadow
every invocation of `codex` or wrap its noninteractive subcommands.

## Resource ownership and footprint

Keep Codex's normal shared-server behavior. Close only the managed terminal
client on hibernation. Do not create a private app-server or pass `--no-daemon`.
Never stop the shared daemon or unrelated sessions.

Start a supervisor when the user launches a managed session. It remains alive
while that session exists, including during hibernation, and exits when the
user leaves the wrapper or the session fails. Supervisors share executable and
adapter code, but not mutable session state. No shared supervisor, per-terminal
relay, session registry, or coordination socket is needed. Block on input,
state events, and timer deadlines instead of continuously polling. Avoid a
resident interpreter, periodic shell subprocesses, and retained terminal history.

Each running client uses a private Unix-socket WebSocket proxy to the shared
server. This carries the agent protocol; it does not coordinate supervisors.
The proxy and PTY close during hibernation. One thread remains per supervisor.

Rust is selected; the actual footprint must be measured. Keep supervisor state
minimal and prefer a single event loop per process. Report memory per supervisor,
combined memory for several sessions, RSS and PSS where available, process
counts, and idle CPU. Shared executable pages can make summed RSS overstate
total memory use. Do not claim a fixed RAM budget before measuring the
implementation. Consider a shared architecture later only if measurements show
that it would provide worthwhile savings.

Shellsaver consumes memory and CPU, so make it optional and support a static
idle screen. Compare measured client memory savings against all helper and
Shellsaver overhead before claiming net savings.

## Adapter contract

Each adapter implements launch, current-session discovery, state inspection,
graceful exit, resume, and cleanup. It reports a resume token, working directory,
and one of `unknown`, `busy`, or `idle` to the supervisor. Agent-specific protocol
and command strings stay out of the supervisor. Only Codex is implemented now.

The Codex adapter uses structured Codex state associated with its client. Track
the TUI's selected conversation, including `/new` and `/resume`; if selection is
ambiguous, disable automatic hibernation. Active descendants and background
terminals prevent hibernation. Unknown state prevents
hibernation. Terminal silence and CPU usage are not idle signals.

Preserve the effective named permission profile when using Codex's remote
transport. Leave hidden feature threads' own restricted permissions unchanged.
Track those threads as work without selecting them as the resume target.
Reject unsupported launch overrides rather than silently ignoring them.

## Idle and wake behavior

The timer runs only while the agent is confirmed idle. User input resets it.
An active turn, approval request, open user-input request, background command,
or active descendant prevents hibernation. Use a monotonic clock.

A new empty conversation has an ID but is not yet resumable. Keep its client
open until a completed turn is saved. Do not create a turn automatically.

Unsent text does not prevent hibernation. Any user input resets the timer, but
the user accepts losing an unsent draft after the idle timeout. Do not infer
agent work from the presence of text in the composer.

At expiration, recheck state and pending input. Request normal TUI exit through
the PTY only when safe. The adapter's exit mechanism must work even when the
composer contains an unsent draft; do not append `/quit` to that draft. Wait for
the client to exit and reap it. Leave the shared server running.
Do not use forced termination as a successful hibernation path. If normal exit
fails, report the failure and do not start a competing resumed session.

Show Shellsaver or a static wake message after cleanup. A keypress wakes the
supervisor and is consumed. Ctrl-C at the idle screen leaves the wrapper instead
of resuming. Missing or failed Shellsaver falls back to the static screen.

On wake, launch a new client and resume the exact recorded session ID
with its working directory and applicable launch options. Do not use `--last`.
Do not replay the initial prompt, attachments, or one-time worktree creation.
Explicit user exit and unexpected process failure leave the wrapper without
automatic restart. If resume fails, show the exact manual resume command.

## Configuration

```zsh
AGENT_IDLE_MINUTES=15
AGENT_IDLE_SHELLSAVER=true
AGENT_IDLE_SCENE=aquarium
```

Zero minutes disables hibernation. Reject negative or nonnumeric values.
Wake on keypress is the initial fixed behavior. Settings apply to each newly
launched wrapper. Do not automatically modify global Codex configuration.
Any required hooks and trust setup must be documented before installation.

## Lifecycle and validation

Each supervisor exclusively owns its session ID, client process, PTY, timer,
adapter connection, and any temporary state. Cleanup cancels waits, reaps the
owned client, closes descriptors, restores the original terminal settings, and
removes temporary state. It does not stop Codex's shared server. A terminal
disconnect ends only its managed session; automatic reconnection is out of scope.
Handled supervisor failures report the last known manual resume command where
available. One supervisor's failure must not affect another session. Abrupt
termination that bypasses cleanup cannot guarantee terminal restoration.
Session logs remain under Codex's normal storage; temporary plugin state
contains no prompt text or credentials.

Verify repeated idle/wake cycles restore the same conversation without leaked
processes or descriptors. Test busy turns, approvals, exit with an unsent draft,
session switching, two simultaneous wrappers, terminal disconnect, supervisor
failure isolation, resize, explicit quit, resume failure, missing Shellsaver,
and interruption during shutdown. Use fake adapters for deterministic
lifecycle tests and an isolated real Codex session for protocol and shutdown
verification. Do not interrupt existing user sessions.

The first implementation must verify the installed Codex version's structured
state integration, session tracking, and clean client exit before enabling hibernation.
If these checks fail, report the specific incompatibility instead of silently
switching to terminal-output parsing or forced termination.

## Sources inspected

- Local `codex --help`, `codex resume --help`, and `codex features list`:
  version 0.162.1 supports `--no-daemon`, explicit resume IDs, and hooks.
- Host process list: separate terminal client and managed app-server exist.
- https://learn.chatgpt.com/docs/app-server
- https://learn.chatgpt.com/docs/cli/reference
- https://learn.chatgpt.com/docs/hooks?surface=cli
- Local `ohmyzsh/tools/shellsaver.zsh`: on-demand rendering and keypress exit.
