# Agent Idle Implementation Plan

Status: implemented. The user selected inline execution.
See [design](../specs/2026-10-13-agent-idle-design.md) and
[verification](../../verification/agent-idle.md).

## Approved scope

One Rust supervisor per managed terminal session. Codex first, modular adapters,
configurable minutes, shared server retained, discarded drafts, keypress wake,
and optional Shellsaver. Leave global configuration unchanged.

## Completed implementation

- [x] Establish installed Codex 0.162.1 transport and schemas. Use Unix WebSockets
  at /rpc, preserve handshake metadata, and retain the normal shared daemon.
- [x] Implement a private bounded proxy without payload logs or terminal history.
- [x] Preserve the selected named permission profile. Reject unsupported remote-mode
  overrides and multiple explicit workspace roots.
- [x] Add validated timer, scene, agent, and launch configuration.
- [x] Separate generic driver/state contracts from Codex-specific behavior.
- [x] Track exact selected IDs, pending requests, turns, descendant work, commands,
  and hidden feature threads. Unknown or ambiguous state prevents hibernation.
- [x] Require a saved conversation. Remove initial prompts and images from resume.
- [x] Implement PTY ownership, resize, bounded nonblocking I/O, signal handling,
  terminal restoration, and owned-child cleanup.
- [x] Use monotonic idle deadlines and recheck ready protocol/input events.
- [x] Request normal client exit with repeated Ctrl-C; timeout is an error.
- [x] Release proxy/PTY/client resources before Shellsaver or a static wake screen.
- [x] Consume wake input, resume the exact ID, and support Ctrl-C cancellation.
- [x] Provide a manual resume command after a known-target failure.
- [x] Add the Zsh plugin with literal argument forwarding and no startup process.
- [x] Document build, installation, configuration, limitations, and extension.
- [x] Pass 20 Rust tests, 15 PTY tests, Zsh tests, formatting, and strict Clippy.
- [x] Verify a real new conversation, hidden title generation, normal client exit,
  exact-ID wake, and second hibernation.
- [x] Measure static hibernation and optional Shellsaver using release builds.
- [x] Reproduce and fix EINTR during Shellsaver wake; verify the interrupted
  resume path and real Codex wake without a new model request.

## Implementation decisions discovered during verification

The lifecycle uses the running event loop, an exit deadline, and a separate wake
function rather than a redundant public lifecycle enum. Resource ownership stays
scoped to each loop iteration.

Codex assigns an ID before an empty conversation is resumable. Automatic
hibernation waits for saved history; no automatic model request is made.

Explicit remote mode drops the normal local client's named permission choice.
The adapter reads effective configuration and forwards the profile ID on user
thread selection. Hidden feature threads retain their restricted permissions.

Normal startup catalogs exceed 13 MiB on this host. The proxy allows messages
up to 64 MiB, frees them as traffic passes, and returns transient allocations
before the idle screen on Linux.

## Verification boundary

Live checks cover Codex 0.162.1, the configured workspace_write permission
profile, a minimal gpt-5.6-luna turn, saved resume, and the downloaded Shellsaver.
Session switching, approvals, descendants, background commands, and failure
paths have deterministic fixture coverage; not every path was exercised against
a real model. No claim of universal Codex-version or configuration compatibility.

Focus wake, adopting existing clients, worktrees, custom CLI profiles, arbitrary
-c overrides, extra workspace roots, other agents, and non-Linux validation
remain outside this release. Source, tests, and supporting documents are kept
in the standalone agent-idle repository. The reference Oh My Zsh checkout and
build artifacts are excluded.
