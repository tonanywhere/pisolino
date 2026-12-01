# pisolino

pisolino supervises interactive AI agents in a terminal and hibernates idle
sessions, preserving the ability to resume the exact same session.

## Language

### Lifecycle

**Agent**:
The AI coding product pisolino wraps: Codex, OMP, Claude, Pi, or OpenCode.
_Avoid_: backend, tool

**Client**:
The running agent process pisolino launched and supervises inside the user's
terminal.
_Avoid_: child, backend

**Supervisor**:
The pisolino process that launches a client, watches it, and hibernates it.

**Supervisor run**:
One supervisor from launch to exit in one terminal. It can span many
hibernations and wakes.
_Avoid_: terminal session

**Unsupervised launch**:
An agent launch pisolino does not supervise: it runs unchanged, with no idle
timer, hibernation, or resume hint. An unsupervised launch is not a client.
_Avoid_: passthrough, bypass, direct launch

**Session**:
The agent's saved, resumable work: its history and identity, as the agent
itself names it.
_Avoid_: conversation, thread, chat

**Session ID**:
The agent's identifier for a session, used to resume it.
_Avoid_: resume ID, thread ID, resume identity

**Side session**:
A session the agent opens beside the main one, such as a side chat. It never
becomes the resume target.
_Avoid_: auxiliary session

**Turn**:
One user prompt and the agent's complete response to it.

**Busy**:
The client is working on a turn or on background work. A busy client is never
hibernated.
_Avoid_: active, running

**Hibernation**:
Freeing the client process while its session is saved, so the same session
can be relaunched later.
_Avoid_: suspend, stop, kill

**Hibernation blocker**:
A condition that keeps a session from hibernating, such as an unknown state or
a launch option that cannot be replayed.

**Shutdown request**:
The input pisolino sends to ask a confirmed idle client to exit before
hibernation.
_Avoid_: interrupt, prepare phase

**Held input**:
User input that arrives during a shutdown request; pisolino keeps it and
delivers it after wake instead of losing it.
_Avoid_: buffered input, drained input

**Wake**:
User input that ends hibernation and relaunches the client.
_Avoid_: restart, resume (reserved for the relaunch of a specific session)

**Wake key**:
A key that wakes a hibernated session from the idle screen.

**Resume**:
Relaunching the client pointed at the exact session it had before
hibernation, identified by its session ID.
_Avoid_: restore, reopen

**Resume target**:
The confirmed session that a wake must return to. A side session or an
unconfirmed session ID never replaces the resume target.
_Avoid_: selected thread, active session, resume identity

**Confirmed idle**:
The adapter-reported state in which hibernation is allowed: the client is
idle and its history is saved.
_Avoid_: inactive, safe state

**Unknown state**:
An adapter state that is not confirmed idle; it conservatively blocks
hibernation.
_Avoid_: ambiguous, busy

**Saved history**:
The client has persisted a completed, resumable turn. A session without saved
history is never hibernated.
_Avoid_: persisted state, empty session, fresh session

**Draft**:
Unsent user input typed by the user. A draft does not block hibernation.
_Avoid_: buffer, pending input

**Idle timer**:
The clock that triggers hibernation after a configurable idle period; it
resets on user input and session selection and never expires while the
client is busy.
_Avoid_: timeout (generic), deadline

### Adapter

**Adapter**:
The agent-specific boundary that observes the agent's protocol and decides
state, session selection, and resume arguments.
_Avoid_: plugin, integration

**Reporter**:
The small extension, plugin, or hook set pisolino injects into the agent so
the agent reports its state to the adapter.
_Avoid_: relay, helper

**State snapshot**:
One complete record of the client's state that the reporter sends to the
adapter: which session is open, whether it has saved history, and whether the
client is busy. Each one replaces the previous; the adapter judges confirmed
idle from the latest.
_Avoid_: observation, snapshot (say state snapshot or screen snapshot)

**Replayed options**:
The launch options pisolino passes again on resume so the session relaunches
with the same settings.
_Avoid_: persistent options, safe options

**Shared server**:
A long-lived agent server several clients connect to; pisolino never stops
it. An owned server is one pisolino started for a single client.
_Avoid_: daemon

**Resume hint**:
The instruction pisolino prints telling the user how to resume the exact
hibernated session: `Resume this session with`, followed by the command.
_Avoid_: wake hint, manual command, reminder

### Terminal

**Shell wrapper**:
The Zsh or bash function that launches an agent through pisolino when the
user types the agent's name. It is loaded by evaluating `pisolino init bash`
or `pisolino init zsh` in the shell's rc file.
_Avoid_: alias, shim

**Terminal restoration**:
Returning the user's terminal to the exact state it had before supervision
began, including modes and screen contents.
_Avoid_: cleanup, teardown

**Idle screen**:
What the terminal shows while a session is hibernated, drawn by the selected
shellsaver.
_Avoid_: static screen, lock screen

**Shellsaver**:
The named idle-screen mode selected by `PISOLINO_SHELLSAVER`. A static
shellsaver is drawn by pisolino; an external shellsaver runs its own program
while the session is hibernated; an embedded shellsaver is code inside the
pisolino binary that runs as a pisolino child. `static` is the static built-in;
`rmatrix` is embedded; the Oh My Zsh scenes (`aquarium`, `logo`, `hermit`,
`party`) and `cmatrix` are external.
_Avoid_: snapshot (say screen snapshot or state snapshot)

### Testing

**Fixture**:
A checked-in stand-in agent that speaks one protocol shape of a real agent;
the protocol reference the test gate runs against. A new agent release adds a
fixture only when its protocol shape changes.
_Avoid_: mock, stub, fake agent

**Release file**:
A file a test creates to let a waiting fixture continue.
_Avoid_: gate (reserved for the verification gate)

**Screen snapshot**:
The rendered terminal screen (text, cursor, mode flags) decoded from a real
PTY byte stream and used as an end-to-end assertion.
_Avoid_: screenshot

**Golden screen**:
The pinned, expected screen snapshot for one test scenario.
_Avoid_: expected output, baseline

**Recorded corpus**:
Captured real agent transcripts, pinned per upstream version, that could be
replayed to verify protocol decisions have not drifted from reality. Not built
yet.
_Avoid_: VCR, cassette

**Gate**:
The assembled verification (`verify.sh`) that must pass before work is
accepted; includes format, lint, unit, fixture, and end-to-end suites, and the
dependency license policy when `cargo-deny` is installed. The hosted workflow
in `.github/workflows/ci.yml` runs most of it on pull requests only; see that
file for its exact steps.
_Avoid_: pipeline

**Live test**:
An opt-in test that talks to the real agent CLI and creates real model
requests; ground-truth audit, never part of the automated gate.
_Avoid_: manual test
