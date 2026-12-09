# Shell wrappers

Shell wrappers live under `shells/`, one folder per shell. Each of `codex`,
`omp`, `claude`, `pi`, and `opencode` is a separate wrapper function, and every
wrapper meets one contract:

- each agent calls the shell's `_pisolino_run`, which runs
  `<binary> -- <agent> "$@"`, passing no settings flags and its arguments
  unchanged;
- `<binary>` is `PISOLINO_BIN`, else `pisolino` on `PATH`;
- a missing binary prints `pisolino: set PISOLINO_BIN or put pisolino on PATH`;
  a non-executable one prints `pisolino: helper is not executable: <path>`;
  both return 127.

When a supported multiplexer is active, the helper exports its launch hint,
because pisolino is the pane's foreground process; see
[compatibility.md](compatibility.md#multiplexers).

Current wrappers:

- `shells/zsh/pisolino.plugin.zsh` — the Zsh wrapper. `pisolino init zsh`
  prints it for `eval` in `~/.zshrc`.
- `shells/bash/pisolino.bash` — the bash wrapper. `pisolino init bash` prints
  it for `eval` in `~/.bashrc`.

`src/init.rs` embeds both files with `include_str!`, so the installed binary
supplies the wrapper and a binary upgrade upgrades it; `shells/` stays the
source of truth.

Each file owns one binary lookup, one launcher helper shared by its five
functions, and the `PISOLINO_DISABLED_AGENTS` splitter and check: at load it
defines no wrapper for a listed agent and removes that agent's stale pisolino
wrapper; see [configuration.md](configuration.md#settings). Nothing is shared
across shells: each copy follows its shell's syntax. To add a shell, create
`shells/<shell>/` meeting the contract and the same disabled-list behavior, and
add `tests/shells/<shell>.<ext>` with the same scenarios, with and without
`HERDR_ENV=1`, plus a binary lookup for every agent; the gate discovers both by
extension. A shell missing on the machine is skipped by the gate; see
[testing.md](testing.md#shell-wrapper-tests).

# Shellsavers

pisolino selects a shellsaver by name; see
[configuration.md](configuration.md#settings) for the flag, variable, and
saved-file precedence. `rmatrix`, the built-in matrix rain, is the default.
`static` draws pisolino's plain message and is the fallback when another
shellsaver cannot start.
The built-ins are `static`, `rmatrix`, `aquarium`, `logo`, `hermit`, `party`,
and `cmatrix`.

`src/shellsaver/` holds one file per built-in. Each exports `SHELLSAVER`, a
`Shellsaver` of one kind: `Static`, which pisolino draws itself; `External`,
which carries its name, a readiness check (`Ready`, or `NotReady` naming the
missing piece), a command builder, and its input mode; or `Embedded`, which
carries its name and a draw function inside the pisolino binary. `build.rs`
discovers the files and generates the table, so adding a shellsaver adds one
file and edits no list.

An embedded shellsaver runs as a pisolino child: `resolve` builds
`/proc/self/exe __shellsaver <name>` with `InputMode::DrawOnly`, and `main.rs`
dispatches that hidden argument before every user-facing command. The child is
the same binary, so it runs through the existing idle-screen runner; the focus
pause below applies to it too. Its readiness is `Ready` while `/proc/self/exe`
exists. `rmatrix` is the embedded shellsaver.

`resolve` in `src/shellsaver/` is the one place that looks up a name, checks
readiness, and builds the command. It returns an `IdleScreen` (`Static`, or a
ready `Program` command with its input mode) or the resolution error (an
unknown name or the not-ready reason). The supervisor resolves once at launch;
a not-ready choice prints the reason there and continues with `static`, never
exiting with an error. The idle screen receives only the resolved `IdleScreen`,
so it never looks up names or checks readiness, and hibernation does not
recheck the choice.

`pisolino shellsaver list` prints the built-ins with their readiness and marks
the selected one; it warns and marks none when the selected name is invalid.
`pisolino shellsaver preview NAME` resolves the same way and prints a not-ready
reason before touching the terminal. It runs the shellsaver without the static
fallback, so it returns when the shellsaver ends.
`pisolino shellsaver set NAME` validates the name and saves it in
`~/.config/pisolino/config.toml`.
`src/config.rs` owns that file through `resolve_shellsaver`,
`save_shellsaver`, and `pause_when_unfocused`; `src/main.rs` dispatches all
three commands to `src/shellsaver/cli/`, and the runner lives in
`src/idle_screen.rs`.

A draw-only shellsaver (`cmatrix` and `rmatrix`) only draws. It receives
`/dev/null` as stdin; pisolino reads the keys with the same wake filter as the
`static` shellsaver, stops the shellsaver on a wake key, and exits on Ctrl-C.
Terminal reports and resizes never wake the session, and a shellsaver that
exits on its own falls back to `static`, never wakes. An own-keys shellsaver
(the Oh My Zsh scenes) reads its own keys: exit 0 wakes, and a SIGINT that
pisolino receives while it runs exits the supervisor, whatever the shellsaver's
exit status. Any other exit or launch failure falls back to `static` with a
message. The terminal is restored on every path.

While a draw-only shellsaver runs, the idle loop enables focus reporting
before spawning it, stops the shellsaver with `SIGSTOP` on focus-out, and
continues it with `SIGCONT` on focus-in; termination sends `SIGCONT` after
`SIGTERM`. The runner honors `pause_when_unfocused`, read in
`Config::parse_with` and in `shellsaver preview`. See
[ADR 0005](adr/0005-draw-only-shellsavers-pause-while-unfocused.md) for the
rationale and the shellsavers it excludes.

To add a shellsaver, create `src/shellsaver/<name>.rs` with a `SHELLSAVER`
that is `Shellsaver::Static`, an `External` declaring `InputMode::DrawOnly` or
`InputMode::OwnKeys`, or an `Embedded` with a draw function. Readiness may
inspect `Options::path` and `Options::zsh_root`. The setting holds only a name;
pisolino never executes command text from a setting.

# Add support for another agent

Terminal handling, idle timing, Shellsaver, and wake behavior are shared. Agent
differences live in `src/adapter/mod.rs` behind two traits:

- `AgentDriver` — `program`, `label`, `initial_args`, `launch` (all
  launch-time preparation), and `resume_hint`.
- `AgentRuntime` — one implementation per agent for state observation, session
  selection, shutdown, and the exact resume arguments. The shutdown contract is
  `request_shutdown`, `shutdown_status`, `shutdown_poll`, and `cancel_shutdown`:
  the runtime reports a `ShutdownStatus` and advances its own protocol; the
  supervisor never sees agent-specific handshake steps.

Existing implementations: `src/adapter/codex.rs`, `src/adapter/omp.rs`,
`src/adapter/claude.rs`, `src/adapter/pi.rs`, and `src/adapter/opencode.rs`.
OMP's driver (`omp.rs`) delegates to `src/adapter/omp/`: `protocol.rs`
(lifecycle records and decoder), `state.rs` (identity and state), `runtime.rs`
(runtime and shutdown), and `launch.rs` (argument classification and launch
token). Pi's driver (`pi.rs`) does the same under `src/adapter/pi/`. OpenCode's
driver (`opencode.rs`) mirrors that layout under `src/adapter/opencode/` and
injects a Bun TUI plugin for each supported major: the v1 reporter from
`src/adapter/opencode_plugin.ts` through `OPENCODE_TUI_CONFIG`, and the v2
reporter directory from `src/adapter/opencode_plugin_v2/tui.ts` through the
`OPENCODE_CLI_CONFIG_CONTENT` overlay built in
`src/adapter/opencode/cli_config.rs`. Claude's driver (`claude.rs`) does the
same under `src/adapter/claude/`: `reporter.rs` (hook reporter and settings),
`state.rs`, `runtime.rs`, and `launch.rs`.

Codex's driver (`codex.rs`) keeps its WebSocket-proxying runtime in
`src/adapter/codex_runtime.rs` and its JSON-RPC decoding in
`src/adapter/codex/protocol.rs`. An `AgentSpec` may set `reporter` to register a
hidden subcommand that the binary runs instead of supervising (Claude's hook
reporter).

How state flows at runtime. For OMP, Pi, Claude, and OpenCode a reporter inside
the client sends state snapshots; Codex has no reporter, and its runtime reads
the proxied WebSocket traffic instead.

```mermaid
flowchart LR
  subgraph Client["Client (agent process)"]
    Reporter
  end
  subgraph Supervisor["Supervisor (pisolino)"]
    Runtime["AgentRuntime (adapter)"] --> Lifecycle["Lifecycle and idle timer"]
  end
  Reporter -- state snapshots --> Runtime
  Lifecycle -- hibernation decision --> Runtime
  Runtime -- shutdown request --> Client
```

## Steps

1. Read `src/adapter/mod.rs` and one existing adapter end to end.
2. Implement `AgentDriver` for how the agent starts, exposes its server, and
   exits.
3. Implement `AgentRuntime` for state observation, session selection, the
   shutdown contract (including the input that triggers exit), and the exact
   resume arguments.
4. Add an `AgentSpec` to `AGENTS` in `src/adapter/mod.rs`. Its `build` returns
   `Agent::Unsupervised` for invocations to leave untouched, else
   `Agent::Supervised` with the driver.
5. Add a transport implementation if the agent uses a different event
   transport; see `src/transport.rs`.

## Terminal restoration

On exit, pisolino restores termios and resets the client's emulator modes
(alternate screen, mouse, focus, bracketed paste), then either prints the
resume hint or hands over to the idle screen.

- The resume hint is written without CSI 3J, so scrollback survives: native
  client output may already have left the alternate screen.
- The selected shellsaver stops with SIGTERM, gets one second to restore its
  alternate screen, then SIGKILL.

## What stays shared

- `src/terminal.rs` — terminal control and restoration.
- `src/lifecycle.rs` — idle timing and hibernation state (`Hibernation`: input
  queue, wake input, reported shutdown status).
- `src/supervisor.rs` — event loop.
- `src/idle_screen.rs` — shellsaver runner and static wake behavior.

Hibernation safety is a shared contract: an adapter that reports unknown state
blocks hibernation. Keep that conservative unless the new agent proves
otherwise.
