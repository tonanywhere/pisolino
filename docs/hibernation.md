# How hibernation works

pisolino frees an idle client and relaunches the exact same session when
you press a key. This page explains when it decides to hibernate and why a
waiting prompt never triggers it.

## Hibernate

```mermaid
flowchart TD
    A[Client running] --> B{Confirmed idle?}
    B -- No --> A
    B -- Yes --> C[Idle timer runs]
    C -- Keystroke --> C
    C -- Busy or unknown --> A
    C -- Idle timer expires --> D[Shutdown request]
    D -- Declined, or typed before it is delivered --> C
    D -- Exits --> E[Idle screen]
```

## Wake

```mermaid
flowchart TD
    A[Idle screen] -- Enter, Space, or a letter --> B[Relaunch with the exact session ID]
    B --> C[Client running]
    A -- Ctrl-C --> D[Exit and print resume hint]
```

## What starts the idle timer

The timer starts only while the adapter reports **confirmed idle**: the client
is idle, its history is saved, and the session ID is known. Anything
else clears it:

- **Busy**: a turn, command, subagent, queued message, or open request.
- **Unknown**: state cannot be established. Unknown always blocks.

Typing resets the timer. If the client declines the shutdown request, the idle
timer re-arms for the full idle period. `PISOLINO_MINUTES=0` disables
hibernation.

## Waiting prompts block hibernation

An approval or question prompt is an unfinished turn, so the client is Busy, not
idle. pisolino learns this from the running client, not from a saved file. A
state file changes only when something happens, and a prompt waiting for you is
not an event, so a file keeps saying "idle".

| Client | Live signal | Why a prompt blocks |
|---|---|---|
| Codex | pisolino proxies the client's app-server connection | an unanswered server request keeps state Busy |
| Claude | the injected reporter reports turn events | no `Stop` arrives while the dialog is open |
| OMP, pi | the injected reporter reports every 250 ms | the client reports itself busy |
| opencode | the injected reporter reads session status | queued and waiting sessions report busy |

A turn that ends with a question in the assistant's final message is idle: no
request is outstanding, and the wake restores the transcript.

For OMP, pi, and opencode the client re-checks eligibility when pisolino sends
the shutdown request, so a stale idle report cannot hibernate a busy session.

## What files are used for

Files answer only "is there saved history?", never "is it idle?":

- Codex: the thread's session file exists, or the thread was resumed.
- Claude: the transcript is non-empty and unchanged for 10 seconds.
- OMP, pi: the session file holds a user and an assistant message.
- opencode: the session has a user message and a completed assistant message.

## Recovering a session

The session is always saved by the client. pisolino keeps the resume
command (session ID, directory, **replayed options**) in memory and prints it
as a resume hint, `Resume this session with` followed by the command, when it
exits or after a failure. Replayed options are the launch options the wake
passes again so the session comes back with the same settings; each adapter
decides which ones it can replay, and prompts, images, and picker options are
never among them. See
[compatibility.md](compatibility.md#codex-command-handling) for the Codex
options. If the supervisor is killed while hibernated, nothing is printed;
recover with the client's own picker, such as `codex resume` or
`claude --resume`.

See [usage.md](usage.md#before-hibernation-can-happen) for the user-facing
conditions and [compatibility.md](compatibility.md#hibernation-blockers) for
the full blocker list.
