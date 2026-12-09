# Compatibility and limits

## Verified environment

- Linux, Zsh 5.9 or bash.
- Codex CLI and shared server shapes covered by the fixtures in
  `tests/fake-bin/`.
- OMP.
- Pi.
- OpenCode, using the TUI-plugin snapshot shapes in
  `tests/fake-bin/opencode-1.19.6` and `tests/fake-bin/opencode-2.4.6`.
- Claude Code, using the hook protocol shape in `tests/fake-bin/claude-2.1.311`.
- Rust is needed to build. The installed executable needs no Rust runtime and
  no Python interpreter.
- The built-in `static` and `rmatrix` shellsavers need nothing extra. The
  optional shellsaver scenes (`aquarium`, `logo`, `hermit`, `party`) need
  `zsh` and an Oh My Zsh checkout; `cmatrix` needs its program on `PATH`. See
  [shellsavers.md](shellsavers.md#choose-one) for the canonical
  requirements.

## Codex command handling

An option is classified by one table in the Codex adapter. It covers the
interactive options Codex's help prints, the picker options of `resume`/`fork`,
the single-dash `-help`/`-version` forms, and the hidden `--yolo` and
`--not-so-yolo` aliases. A supervised launch keeps `-C`, attached `-C/path`,
`-m`, `-s`, `-a`, `--no-alt-screen`, `--approve-for-me`, and `-i/--image`
attachments; each image option consumes its variadic image values. The compact
short forms Codex accepts (`-mVALUE`, `-sVALUE`, `-aVALUE`, `-pVALUE`,
`-cVALUE`, `-CVALUE`, `-iVALUE`) are mapped too. A user-supplied `--remote` is
dropped and replaced by pisolino's own endpoint, and `--full-auto`, which
0.170.0 rejects and no help lists, is unmapped.

An option the table does not map — any `--x`, `--x v`, `--x=v`, `-z`, or
`-z=v` — makes the launch unsupervised: Codex runs exactly as typed, with no
`--remote`, no permission injection, and no idle timer. This also covers an
option a newer Codex release adds before the table lists it. Only the first
non-option token is matched against the subcommand table, so prompt words that
name a command are not mistaken for one; a subcommand a newer Codex release
adds is read as a prompt and the launch stays supervised, and nothing detects
it automatically.

A non-TTY stdin makes the launch unsupervised too: piped input runs plain
Codex, with no `--remote` and no idle timer. That is the same Codex you get
without pisolino, and interactive Codex rejects piped stdin (`stdin is not a
terminal`), so use `codex exec` for piped work. A redirected stdout gets no
such fallback: only an unsupervised launch accepts one, and a supervised
launch exits with `run in an interactive terminal`. Every unsupervised Codex
launch replaces the pisolino process, so the original arguments, stdin,
stdout, stderr, exit status, and signals reach the shell as if pisolino were
not there.

The non-interactive subcommands (`exec`/`e`, `review`, `login`, `logout`,
`mcp`, `plugin`, `app-server`, `remote-control`, `completion`, `update`,
`doctor`, `sandbox`, `debug`, `apply`/`a`, `queue`, `archive`, `delete`,
`migrate-rollouts`, `migrate-nfs-db`, `unarchive`, `cloud`, `exec-server`,
`features`, `help`, `agents`) and `--version` run unsupervised, without a PTY;
the OMP, Pi, and OpenCode equivalents behave the same.

Help and version flags run Codex unsupervised wherever they appear before
Codex's own `--`, for example `codex --help`, `codex -V`, `hello --help`,
`resume SESSION PROMPT --help`, `fork -h`, and the single-dash
`-help`/`-version` forms. Mapped option values, variadic image values, and
tokens after Codex's own `--` are not mistaken for help. `fork` without help
stays supervised.

Wake replays exactly the replayed options, in their original spelling:
`-m/--model`, `--enable`, `--disable`, `--local-provider`, `-p/--profile`,
`-c/--config` unless its key is a permission setting, `--oss`,
`--strict-config`, `--search`, `--no-alt-screen`, and
`--dangerously-bypass-hook-trust`. Prompts, `--` and everything after it,
images, `--remote`, and the picker options (`--last`, `--all`,
`resume --include-non-interactive`) are never replayed; the working directory
is passed as `-C <session cwd>`. `--worktree` is launch-only and never
replayed: Codex 0.170.0 rejects it on `resume` (`--worktree` supports new
interactive sessions, `codex fork`, `codex exec`, and `codex exec fork`).

The 0.170.0 Codex client refuses a permission override on a resume over
`--remote`, the transport pisolino uses, and its 0.172.0 app server keeps the
session's saved permission state instead. Permission options are therefore
explicit choices — pisolino never injects the configured `default_permissions`
profile — that are not replayed: `-s/--sandbox`, `-a/--ask-for-approval`,
`--approve-for-me`, `--yolo`, `--not-so-yolo`,
`--dangerously-bypass-approvals-and-sandbox`, and a `-c` key of
`sandbox_mode`, `sandbox_workspace_write`, `default_permissions`,
`permissions`, `approval_policy`, or `approvals_reviewer`. A supervised launch
that resumes a session with one runs plain Codex, unsupervised, as typed.
`-p/--profile` and a non-permission `-c` resume normally. `--no-daemon`,
`--add-dir`, and `--remote-auth-token-env` cannot run beside pisolino's
`--remote` either, so they also run plain Codex, unsupervised.

A mapped option with a missing value, a custom profile, `-c`, and
`--worktree` stay supervised; Codex still validates those arguments.

Pisolino's own help is recognized only before the `--` agent delimiter. Codex
arguments after that delimiter, including a literal prompt after Codex's own
`--`, remain Codex input.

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
user and is removed on normal exit. If the server is not already running,
the driver starts it through Codex's normal server command.

Proxy limits:

- The bridge raises tungstenite's default limits to Codex's own 64 MiB frame
  cap, because startup catalogs can exceed 13 MiB. It also forwards the
  server's `x-codex-websocket-max-unfragmented-message-bytes` header.
- A watchdog closes both sockets at one total deadline, because per-read
  timeouts cannot bound a peer that trickles bytes.
- A connect that stalls leaves its helper thread blocked until the server
  answers.
- After a large frame, a socket is rebuilt to release its buffers only when it
  holds no partial or unread data, because rebuilding resets its parser.

Codex connects through its explicit remote transport even though the server is
local. That mode differs from Codex's normal local server mode for some
configuration features.

The driver reads the effective configuration and forwards its selected named
permission profile when you requested no explicit permission or sandbox
setting. Explicit permission options remain under Codex's control; Pisolino
never replaces them with a cwd default. The list of options that count is in
[Codex command handling](#codex-command-handling). Named permission profiles
are preserved through their profile IDs, so the server applies their
filesystem and network settings. No configuration file is edited.

A launch that selects a config profile (`-p/--profile`) is served by an owned
server instead of the shared server. `--profile` layers
`$CODEX_HOME/<name>.config.toml` on the client, and a remote client's provider
override is not honoured by the shared server: resuming a session whose provider
differs fails with `modelProviderMismatch` (observed with `-c model_provider=…`).
Pisolino starts `codex app-server --listen unix://<private socket>` with the
profile's top-level scalar keys as `-c` overrides, and reuses that server while
the forwarded values are unchanged; editing the profile file between
hibernation and wake restarts it with the new values. It stops the server's
process group when the supervisor exits. A profile that needs Codex's own
layering — tables, arrays, inline tables, multi-line strings, a missing or
unreadable file, or any line Pisolino cannot forward exactly — keeps the shared
server instead of starting an owned server with part of the profile missing;
file reasons are recorded in the debug log, and a running owned server is
stopped first. An unusable profile name (`/`, `..`, a leading `-`, or a
non-UTF-8 value) keeps the shared server without a debug line. If the owned
server exits or does not accept a connection within five seconds, the launch
aborts with `Codex profile server <name> did not start`; there is no fallback
at that point.
SIGKILL of the supervisor cannot clean up: that server and its temporary socket
directory stay behind. The socket directory is mode 0700 because Codex refuses
a socket whose parent other users could write to. Readiness means a real
connection, not a successful bind. The server leads its own process group, so
any MCP processes it spawns stop with it.

The shutdown request is Ctrl-C written to the PTY and repeated until the client
exits. Codex 0.166 detaches from the task, closes its transport, and asks the
terminal for its device attributes while doing so. Input that arrives after the
shutdown request reached the client therefore does not revoke hibernation, and
a client killed by SIGINT or exiting 130 after a requested shutdown still
counts as a clean hibernate exit. Only input arriving before the request is
delivered cancels the automatic shutdown. A Codex exit with code 130 or SIGINT
within two seconds of a Ctrl-C typed by the user is likewise a deliberate exit;
any other such exit is a client failure.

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
- Side sessions or subagent navigation make root selection ambiguous, which
  disables automatic hibernation.
- A background command's exit is not observable.
- A hidden feature thread, such as title generation, is working. Such threads
  do not replace the saved session or inherit broader permissions.

Existing running clients are not adopted. Terminal focus is not tracked while
a client runs; while hibernated, focus reports only pause a draw-only
shellsaver (see
[shellsavers.md](shellsavers.md#pauses-when-you-look-away)). Terminal
reconnection is outside this version.

## Configuration file

Invalid TOML in the config file now stops launches; see
[configuration.md](configuration.md#settings).

## Process and terminal behavior

- The supervisor exits after a deliberate client exit or an unexpected
  failure. A failed graceful exit does not trigger an automatic restart.
- Error handling closes only the owned TUI process group and restores the
  terminal where possible. The shared server is never stopped.
- SIGKILL cannot run terminal restoration.
- The agent's normal folder-trust prompt still applies. Complete it yourself
  before using a new directory; pisolino does not change trust settings.

## Multiplexers

Inside Herdr (`HERDR_ENV=1`), each shell wrapper launches an agent with
`HERDR_AGENT=<agent>`, so Herdr associates the pane with that agent; without
the hint, the pane's agent is unlabeled. The hint has to be present when the
wrapper starts pisolino, because Herdr reads it from the pane's foreground
process environment (`/proc/<pid>/environ`); pisolino cannot add it later.

- Other multiplexers need nothing at launch; the wrapper passes their
  variables, hooks, and terminal reports through unchanged.
- Exporting `HERDR_AGENT` globally is unsupported.

### tmux

All supported agents hibernate, wake, and exit normally inside tmux; nothing
else is needed. Pi and Claude print advisory warnings about tmux's
`extended-keys` and `focus-events`; they come from the agents. Set both to `on`
in `~/.tmux.conf` to silence them. `focus-events` also lets a hibernated
`rmatrix` or `cmatrix` pause while the pane is in the background; without it
the animation keeps running.

### Herdr restore

Herdr is a terminal multiplexer that keeps agent panes running across detach
and reattach. Pisolino supervises one live client and keeps no state for a
pane that is not running, so a Herdr server restart cannot restore a hibernated
session through pisolino; Herdr restores the layout and, for supported agents,
the session reference its integration reported.

Herdr's native agent restore may relaunch a reported agent outside pisolino,
so a restored pane may not be supervised until an agent is started through a
wrapper again.

Codex reports that reference only at the first turn, not on launch. A Codex
pane from a resumed session or without a first message is not restored; see
[limitations.md](limitations.md#codex).

## OMP adapter

OMP's normal TUI remains in control. Pisolino loads its reporter as a private
lifecycle extension alongside any user extension, using the compatible
trusted-extension flag when requested. It does not modify OMP's source, global
settings, or user configuration.

A non-TTY stdin runs OMP unsupervised, without a PTY.

Hibernation requires saved history and a confirmed idle session; an
allocated session path alone is not enough.

Unknown long options with a separate following token, and built-in options
shadowed by a user extension (notably separate-token `--plan`), disable
automatic hibernation conservatively because whether they take a value cannot
be reconstructed safely. This includes separate-token values for loader options
such as `--hook`, `--extension`, and `--trusted-extension`: an extension may
register the same long name as taking no value. Inline loader values are still
replayed when their upstream meaning is unambiguous. A flag-looking token
after `--plan` stays a separate flag rather than becoming its value, because an
extension may re-register `--plan` as taking no value. The original launch
arguments remain available to the running TUI, and the known options that can
be replayed are kept for exact-session wake.

Running background work, subagents, queued messages, and pending result
delivery block hibernation until the work completes and its result is
delivered.

Accepted limits in this version: foreground `!` commands, foreground Python
execution, and hidden scheduled work are not complete blockers. Active turns and
unknown lifecycle state always block hibernation.

## Pi adapter

Pi's normal TUI remains in control. Pisolino loads its reporter as a private
lifecycle extension with a repeatable `--extension` flag, alongside any user
extension. It does not modify Pi's source, global settings, or user
configuration. Pi runs the reporter under Node.

Hibernation requires a saved session file and a confirmed idle session; an
allocated session path alone is not enough. Resume uses the exact file:
`--session <session-file>` plus the replayed launch options. Pi opens the
session in its own working directory, so resume never adds a working-directory
option.

Supervised and unsupervised commands:

- Interactive launches are supervised. `-p/--print`, `--mode`, `--export`,
  `--list-models`, `--help`/`-h`, `--version`/`-v`, `--no-session`, non-TTY
  stdin, and the management subcommands (`install`, `remove`, `uninstall`,
  `update`, `list`, `config`, `auth`, `mcp`) run unsupervised, without a PTY.
- `--no-session` runs unsupervised because an ephemeral session can never be
  resumed.

Resume arguments never replay prompts, `@file` attachments, or one-shot
selectors: `--continue`/`-c`, `--resume`/`-r`, `--session`, `--session-id`,
`--fork`, and `--name`/`-n`. `--name` is dropped so wake cannot rename the
session.

Unknown long options with a separate following token disable automatic
hibernation conservatively because whether they take a value cannot be
reconstructed safely; inline `--flag=value` forms are still replayed. An
unknown short option also disables hibernation, and Pi rejects it at launch.

## OpenCode adapter

OpenCode 1 and OpenCode 2 keep their normal TUI. Pisolino injects a lifecycle
reporter for each major without editing OpenCode's source, global settings, or
user configuration: v1's reporter file travels through a temporary
`OPENCODE_TUI_CONFIG`; v2's reporter directory travels through
`OPENCODE_CLI_CONFIG_CONTENT`, an overlay whose only key is `plugins` (see
[configuration.md](configuration.md#opencode-2-plugin-overlay)).

Each reporter names its major in every state snapshot. Confirmed idle requires
a known major; a second reporter that reports a different major leaves the
state unknown.

Hibernation requires a confirmed idle session with saved history: at least one
user message and one completed assistant message. For v1 a snapshot is busy
while any session is busy or retrying, including subagent sessions. For v2 a
snapshot is busy while any session appears in the active-execution map. A
missing or uncomputable busy value is unknown and blocks hibernation. The
home screen and other non-session routes have no session identity, so they
never hibernate and they clear the resume target without revoking the
connection; a wake that lands on the home screen therefore stays unknown.
Before the first completed turn, a session has no saved history, so the adapter
reports unknown rather than busy; hibernation is blocked either way.

The default v2 launch is a TUI client of a detached background service that
survives client exit; `--standalone` uses a private server that dies with the
client. Pisolino keeps the launch mode it was given and never stops the shared
server.

Invocations that run unsupervised:

- stdin is not a TTY;
- `OPENCODE_TUI_CONFIG`, `OPENCODE_PURE`, or `OPENCODE_CLI_CONFIG_CONTENT` is
  already set, so OpenCode would replace, block, or overwrite the reporter;
- `--help`/`-h`, `--version`/`-v`, `--pure`, `--wizard`, `--completions`, or
  `--server` appears before `--`;
- an option neither OpenCode 1.19.6 nor OpenCode 2.4.6 defines appears;
- the first positional is a subcommand from either table (`run`, `serve`,
  `session`, `service`, `mini`, and the rest).

Launch classification is the union of the older and newer option and
subcommand tables. Resume replays only the options the reported major accepts;
an option that major rejects blocks hibernation instead of producing a failed
resume. OpenCode 2 exits 1 on an unknown flag, so a replay can never carry one.
Replayed options keep their original token form: v1 keeps its remaining value
and boolean options, including `--log-level` casing; v2 keeps `--standalone`,
`--auto`, `--yolo`, `--dangerously-skip-permissions`, `--print-logs`, and
`--log-level` with its lowercase choices only. One-shot selectors and input
(`--continue/-c`, `--session/-s`, `--fork`, `--prompt/-p`) and the project
positional are never replayed.

Resume arguments are the confirmed project directory followed by the saved
session: `opencode '<cwd>' '--session' 'ses_…'`, plus the replayed options.
OpenCode 2 prints the same kind of exit epilogue as v1
(`Continue  opencode -s <id>`); both are left in place.

The adapter tracks the OpenCode 1 and 2 shapes above and does not probe the
installed version; see [limitations.md](limitations.md#opencode) for the
unknown-option rule.

## Claude adapter

Claude Code has no server or extension API, so the adapter observes its
lifecycle through hooks. Each supervised launch injects its reporter as a hooks
document with `--settings <inline JSON>`; the user, project, and managed Claude
configuration are never read or written. Every hook runs the pisolino
executable itself, which forwards a reduced record (ids, event name, and
background-task counts, never prompt or tool content) to a private Unix datagram
socket owned by the supervisor. Only turn boundaries are forwarded —
`SessionStart`, `UserPromptSubmit`, `Stop`, `StopFailure`, `Notification`,
and `SessionEnd`; per-tool and compaction events are dropped. The reporter prints
nothing and exits successfully on every failure path, because Claude shows hook
failures in its UI and treats exit 2 as a block. The shutdown request is Ctrl-C
sent through the PTY; as for Codex, input that arrives after the request is
delivered cannot revoke it.

Supervised and unsupervised commands:

- Interactive launches are supervised. `-p/--print`, `--help`, `--version`,
  `--bg/--background`, `--cloud`, `--remote`, `--teleport`, `--desktop`,
  `--tmux`, `--init-only`, and `--exec` run unsupervised, without a PTY, as do
  the management subcommands (`agents`, `auth`, `mcp`, `plugin`, `plugins`,
  `doctor`, `update`, and the rest of Claude's own command list).
- A non-TTY stdin also runs Claude unsupervised, without a PTY.
- A subcommand name that appears as an option value, for example
  `--model agents`, is not mistaken for a command.
- The original options are replayed on wake. `--worktree/-w`, `--environment`,
  `--remote-control/--rc`, `--channels`,
  `--dangerously-load-development-channels`, unknown short flags, and unknown
  long options with a separate value cannot be replayed: the launch stays
  supervised but never hibernates.
- Options that select a session (`--resume/-r`, `--session-id`, `--from-pr`,
  `--name/-n`, and the `--continue/-c` and `--fork-session` flags) are never
  replayed; wake passes the exact session instead. An inline variadic value
  (`--add-dir=...`) ends capture, so the tokens after it are prompts and stay
  out of the replayed options.

Hibernation requires a confirmed idle session with saved history. Two extra
guards apply:

- The session transcript must exist, be non-empty, and have an mtime at least
  10 seconds old. Hook payloads alone do not prove the file is flushed, and a
  missed busy event would otherwise let the idle timer hibernate during live
  work. The resume target carries the supervisor's launch cwd, never the hook's,
  which drifts with `cd`.
- A `Stop` or `StopFailure` only applies to the turn whose `prompt_id` matches;
  an event without a prompt id never ends a turn. A `Stop` without a preceding
  prompt for the same session is therefore not proof of a saved turn. Sessions
  cleared in the TUI drop the resume target even if a spurious `Stop` follows.
  A `StopFailure` ends the turn without saving history: state stays unknown
  until a later `Stop`.

Accepted limits in this version:

- A user-supplied `--settings` replaces the injected document, so such launches
  are supervised but never hibernate. Repeated `--settings` values do not merge;
  the last one wins.
- `--bare` and `--safe-mode` produce no hook events (observed on 2.1.311), so
  those launches never hibernate. `disableAllHooks` and a managed
  `allowManagedHooksOnly` are documented Claude settings with the same effect;
  the fixture does not model them. A `--setting-sources` value does not suppress
  the injected hooks (observed on 2.1.311).
- A `/resume` into a session started in another worktree reports a transcript
  path that does not exist. The adapter then searches Claude's project
  directories for the session; if none is found, the launch never hibernates.
- Background and scheduled work is visible only through the `background_tasks`
  and `session_crons` arrays on `Stop`. A background task that finishes without
  waking the session keeps hibernation blocked until the next `Stop`.
- An interrupted turn (Esc) fires no hook event in Claude Code 2.1.311, so the
  turn stays `Busy` (`turn_active` remains true) and hibernation stays blocked
  until the next completed turn. The `idle_prompt` notification repeats after a
  completed turn, not after an interrupt.
- A Claude exit with code 130 is a deliberate exit only within two seconds of a
  forwarded Ctrl-C or during a requested shutdown. Any other 130 is reported as
  a client failure.
- Compaction is not tracked separately; the transcript-age guard and the
  five-second shutdown timeout are the only protection if the idle timer expires
  during a long compaction.
- A shutdown that times out is reported as a failure, and the transcript remains
  resumable by hand.
