# pisolino

pisolino supervises interactive AI agent clients in a terminal and hibernates
idle conversations, preserving the ability to resume the exact same session.

## Language

### Lifecycle

**Client**:
The supervised agent process (Codex, OMP, Claude, pi, or opencode) running inside
the user's terminal.
_Avoid_: agent, child, backend

**Unsupervised launch**:
An agent launch pisolino does not supervise: it runs unchanged, with no idle
timer, hibernation, or resume hint. An unsupervised launch is not a client.
_Avoid_: passthrough, bypass, direct launch

**Hibernation**:
Freeing the client process while its conversation is saved, so the same
session can be relaunched later.
_Avoid_: suspend, stop, kill

**Wake**:
User input that ends hibernation and relaunches the client.
_Avoid_: restart, resume (reserved for the relaunch of a specific conversation)

**Resume**:
Relaunching the client pointed at the exact conversation it had before
hibernation, identified by a specific resume ID.
_Avoid_: restore, reopen

**Resume target**:
The confirmed conversation identity that a wake must return to. A side
conversation or an unconfirmed identity never replaces the resume target.
_Avoid_: selected thread, active session

**Confirmed idle**:
The adapter-reported state in which hibernation is allowed: the client is
idle and its history is saved.
_Avoid_: inactive, safe state

**Unknown state**:
An adapter state that is not confirmed idle; it conservatively blocks
hibernation.
_Avoid_: ambiguous, busy

**Saved history**:
The client has persisted a completed, resumable turn. A conversation without
saved history is never hibernated.
_Avoid_: persisted state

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

**Resume hint**:
The instruction pisolino prints telling the user how to resume the exact
hibernated session.
_Avoid_: hint, reminder

### Terminal

**Terminal restoration**:
Returning the user's terminal to the exact state it had before supervision
began, including modes and screen contents.
_Avoid_: cleanup, teardown

**Shellsaver**:
The named idle-screen mode selected by `PISOLINO_SHELLSAVER`. `static` is
drawn by pisolino; the Oh My Zsh scenes (`aquarium`, `logo`, `hermit`,
`party`) and `cmatrix` run their own programs while the conversation is
hibernated.
_Avoid_: snapshot (reserved for test assertions)

### Testing

**Fixture**:
A checked-in fake agent that speaks a pinned version of a real agent's
protocol; the protocol reference the test gate runs against.
_Avoid_: mock, stub, fake agent

**Screen snapshot**:
The rendered terminal screen (text, cursor, mode flags) decoded from a real
PTY byte stream and used as an end-to-end assertion.
_Avoid_: screenshot

**Golden screen**:
The pinned, expected screen snapshot for one test scenario.
_Avoid_: expected output, baseline

**Recorded corpus**:
Captured real agent transcripts, pinned per upstream version, replayed to
verify protocol decisions have not drifted from reality.
_Avoid_: VCR, cassette

**Gate**:
The assembled verification (`verify.sh`) that must pass before work is
accepted; includes format, lint, unit, fixture, and end-to-end suites, and the
dependency license policy. The hosted workflow in `.github/workflows/ci.yml`
runs most of it on pull requests and `main`; see that file for its exact steps.
_Avoid_: pipeline

**Live test**:
An opt-in test that talks to the real agent CLI and creates real model
requests; ground-truth audit, never part of the automated gate.
_Avoid_: manual test
