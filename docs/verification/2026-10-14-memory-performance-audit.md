# Agent-idle memory and performance audit

Date: 2026-10-14

## Scope and conclusion

Preserve the current user-visible behavior while critically examining the AI-generated implementation. The reported active-supervisor footprint of approximately 80 MB is unacceptable as normal overhead.

The main bloat comes from fully decoding protocol data the supervisor does not need, retaining oversized WebSocket buffers, and leaving freed allocations resident during active sessions. These costs are not inherently necessary for idle supervision.

All MB figures in this report are decimal: 1 MB = 1,000,000 bytes. Linux `/proc` memory counters were converted from KiB accordingly. Measurements exclude Codex child processes.

This was an investigation and audit, not an implementation. No production source changes or live Codex model requests were made.

## Evidence

### Live process observation

An observed active supervisor had one thread, 84.54 MB RSS, and 82.11 MB anonymous memory. Its main heap accounted for approximately 67.77 MB resident memory, with another anonymous mapping accounting for approximately 14.18 MB.

This rules out a large runtime thread pool or binary mappings as the explanation for that observed footprint. It does not establish the exact split between live allocations and freed allocator storage.

The observed process ran a binary from another checkout. It exited before its checksum could be compared with the audited release binary, so identical source provenance is unverified. The controlled experiments below demonstrate the allocation mechanism in the audited checkout, not the exact allocation history of the user's original session.

### Full-supervisor synthetic workload

The release binary was exercised with a temporary fake daemon and fake Codex client. Synthetic catalog entries contained a name, description, and nested input-schema fields. The larger workload used 33,000 entries; it is an object-rich stress workload, not a captured real catalog.

Experimental allocator instrumentation measured glibc allocations at polling boundaries. The trimming variant called `malloc_trim(0)` at those boundaries; this was a diagnostic experiment, not a recommended production policy.

| Workload | Settled supervisor RSS | Peak supervisor RSS |
|---|---:|---:|
| Small startup messages | 2.86 MB | 2.86 MB |
| 4.24 MB synthetic catalog | 39.83 MB | 39.83 MB |
| 4.24 MB catalog with experimental trimming | 11.41 MB | 39.36 MB |
| 13.99 MB synthetic catalog | 31.03 MB | 124.28 MB |
| 13.99 MB catalog with experimental trimming | 30.93 MB | 124.24 MB |

After the 4.24 MB workload without trimming, allocator accounting showed approximately 8.77 MB live arena allocations and 28.57 MB free arena storage.

After the 13.99 MB workload, approximately 28.27 MB of arena allocations remained live. Trimming barely reduced settled RSS in that case: owned buffers cannot be reclaimed merely by asking the allocator to return free pages.

All completed fake workloads exited successfully and restored terminal settings.

### Isolated parser experiment

A disposable Rust benchmark used the installed release dependencies. It compared the current full `serde_json::Value` approach with a selective envelope visitor that extracts envelope metadata and validates/discards the unused body using `IgnoredAny`.

Both variants held the same 13,992,054-byte synthetic input. Parsing and dropping were repeated five times; timing figures are means from that experiment, not benchmark medians or production latency guarantees.

| Parser-only experiment | Full JSON tree | Selective envelope prototype |
|---|---:|---:|
| Peak process RSS | 123.54 MB | 16.06 MB |
| Average parsing and cleanup | 106.94 ms | 8.40 ms |

The full-tree path held approximately 106.14 MB of live arena allocations while parsed, plus 16.10 MB of allocator mmap storage including the input and array storage. The selective path added approximately 96 live arena bytes relative to its input-stage measurement.

The selective experiment was approximately 12.7 times faster. It rejected both a malformed nested JSON example and trailing garbage.

This prototype does not implement the complete adapter or prove behavior equivalence. It establishes the avoidable cost of materializing an irrelevant structured body. Payload shape affects amplification; these figures must not be treated as a universal expansion ratio.

## Findings and priorities

### Priority 1: eliminate unconditional full-message materialization

Location: `src/supervisor.rs:149-160`.

Every text message in both directions is decoded into a complete `serde_json::Value`. Server messages are inspected for state updates. Client messages are inspected for state updates and occasionally modified to preserve a permission profile.

The adapter mostly needs small facts: session identity, busy/idle state, saved-history availability, outstanding server requests, command completion, descendant state, and permission metadata. It does not retain conversation contents.

Examples of unnecessary decoding in `src/adapter/codex.rs:447-611`:

- Thread selection inspects metadata and whether `turns` is nonempty, not the contents of every turn.
- Command completion needs identifiers, item type, exit-code presence/type, and status, not the command-output body.
- Turn completion marks the selected session as persisted; its content is not needed.

Recommended change: selectively deserialize required fields and validate/discard everything else. This must apply to bulky bodies inside state-relevant messages too, not just to a blacklist of catalog methods.

Compatibility constraints:

- Preserve current malformed-message invalidation and unknown-state behavior.
- Preserve handling of server requests, including methods outside a narrow known-method whitelist.
- Preserve auxiliary/hidden-thread permission behavior.
- Preserve arbitrary JSON field order and existing accepted input semantics; an optimization must not silently tighten validation.
- Preserve exact forwarding for messages that do not require mutation.
- Materialize or rewrite only the client requests that genuinely require permission injection.

Expected benefit: substantial reduction in transient allocation, allocator fragmentation, parsing CPU, and time spent blocking the single-threaded event loop. The isolated experiment proves the irrelevant-body opportunity; full adapter gains remain unmeasured.

### Priority 2: release oversized transport storage and reduce payload copies

Location: `src/transport.rs:17-18,57-61,93-260`; installed tungstenite 0.28.0 frame codec.

The proxy owns two WebSocket legs. Tungstenite reserves incoming frame storage and formats outgoing frames into an output `Vec`. Its frame writer reserves capacity and drains transmitted bytes without shrinking capacity.

`write_buffer_size(0)` makes writes eager. It does not mean zero-copy or release-after-send.

The approximately 28.27 MB of live allocations after a 13.99 MB response is consistent with payload-sized transport buffers. The code and allocator measurements support that explanation, but no allocation-stack profile established an exact per-buffer attribution.

Recommended change: release oversized buffers after they are drained and avoid unnecessary full-payload copies. Current public configuration does not provide a simple switch to accomplish this. A targeted transport/dependency change is justified if needed to meet the sustained-memory target.

Do not lower the 64 MiB message/frame limit merely to reduce memory: the repository documents legitimate startup catalogs exceeding 13 MiB. These limits are ceilings, not eager 64 MiB allocations.

A smaller configured read buffer can shave baseline overhead but cannot solve retained large-frame capacity.

A replacement or lower-level frame path must preserve masking, fragmentation, control frames, close handshakes, UTF-8/JSON handling, partial reads/writes, permission rewriting, and backpressure. A trivial raw socket tee is not an established equivalent implementation.

### Priority 3: use allocator trimming only as supplementary reclamation

Location: `src/supervisor.rs:113-117`.

The existing Linux `malloc_trim(0)` call occurs after the client closes, not during an active session.

The experiment shows trimming can reclaim substantial freed JSON-tree storage in some workloads, but cannot reclaim still-owned transport buffers or remove the allocation peak.

If needed after the structural fixes, reclaim memory after exceptional large-message bursts once temporary objects have been dropped. Do not trim on every message or treat trimming as the primary solution.

### Priority 4: remove small hot-loop allocation waste

Location: `src/supervisor.rs:233-259`.

The polling-descriptor vector is allocated repeatedly despite a small fixed upper bound. A stack array avoids this allocation without changing the event model.

This is a concrete simplification, but it does not explain tens of MB of memory.

### Lower priority: PTY queue storage and copying

Location: `src/supervisor.rs:18,35-40,135-137,271-293`.

Input and output use `VecDeque<u8>` queues capped at 1 MiB each. Data is copied into the queues; drained capacity can remain allocated.

A simpler bounded pending-buffer design may reduce smaller overhead if measurements justify it. Do not replace demand-grown queues with large eagerly resident buffers just to reduce code, and do not remove backpressure protections.

### Code simplification, not a significant memory fix

Location: `src/adapter/mod.rs:17-48`.

The generic driver/adapter traits and factory currently have one implementation. If only present Codex behavior matters, this plumbing is a candidate for simplification. It is not responsible for the measured memory bloat: collapsing it saves small allocations and indirection, not tens of MB.

Do not mix broad architectural cleanup into the first memory fix solely to make the patch look simpler.

## Architecture decisions

### Keep reliable protocol observation unless an equivalent source is proven

The current behavior requires the exact selected session, approvals/server requests, command activity, descendant activity, and permission state. Terminal silence does not establish that it is safe to close a client.

The official app-server documentation describes connection-local subscriptions. `thread/read` reads metadata without subscribing; it does not establish a way to mirror another TUI connection's selected session and complete event stream.

No equivalent independent observer mechanism was established during this audit. Eliminating the proxy is therefore not a demonstrated behavior-preserving shortcut. That is an evidence limitation, not a claim that an alternative can never exist.

Reference: <https://developers.openai.com/codex/app-server>.

Online protocol documentation can drift relative to the installed Codex version; an implementation must verify compatibility against that version.

### Keep necessary safety mechanisms

Do not remove or weaken:

- Busy, approval, command, descendant, ambiguous-selection, and unknown-state guards.
- Exact saved-session resume, with no initial prompt or attachment replay.
- Permission-profile preservation.
- Owned-client/process-group cleanup while preserving the shared server.
- Terminal restoration and signal handling.
- Secure private socket creation and cleanup.
- Backpressure and legitimate protocol-size support.

### Avoid unrelated changes

- No async runtime, caches, or new abstraction layer: the supervisor is already single-threaded and event-driven.
- No periodic polling rewrite: the existing loop blocks in `poll` on events or deadlines.
- No speculative dependency removal: `libc` supports PTY/signals/poll, `tempfile` secures the private endpoint, and the WebSocket library provides protocol behavior that cannot simply be deleted.
- No caching the configuration preflight without a freshness contract; configuration changes must not silently alter permissions on resume.
- No binary-stripping or thread-count project: the binary is already size-optimized and the observed process had one thread.

## Proposed acceptance criteria

These are engineering targets, not achieved results:

1. At most 5 MB sustained supervisor RSS after large-message processing and pending transmission finish.
2. At most 35 MB transient peak RSS for the measured 13.99 MB catalog workload.
3. No accumulating retained memory across repeated large messages, turns, hibernation, and wake.
4. Preserve busy/approval protection, exact resume ID, permissions, terminal restoration, and owned-process cleanup.
5. Verify large histories, command output, initial requests/attachments, fragmented messages, and stalled peers rather than relying only on a catalog example.
6. Measure the full release supervisor, not just a parser prototype. Record RSS, peak RSS, live/free allocator accounting, and CPU/time under identical workloads.

The measured small-message baseline is approximately 3 MB. A sustained footprint near that baseline is the appropriate direction; approximately 80 MB should not be accepted as normal overhead.

## Verification performed

- Built the current release binary with `cargo build --release`.
- Inspected live `/proc` memory mappings and thread count without attaching a debugger or modifying the running session.
- Exercised fake full-supervisor workloads with small startup messages and 4.24 MB/13.99 MB synthetic catalogs.
- Compared full JSON materialization with selective validating parsing using the installed Rust dependencies.
- Checked rejection of malformed nested JSON and trailing garbage in the selective parser experiment.
- Ran a fake-session runtime smoke: busy work prevented early hibernation; idle hibernation occurred; the owned client was removed; the exact session resumed; exit status was zero; terminal settings were restored.
- Removed disposable benchmark, fake-client, and allocator-instrumentation files.

No production optimization has been implemented or claimed as verified by this report.

## Implementation status — 2026-10-14 (appended)

The sections above are the original investigation: findings, priorities, and
proposed targets only. The work below is the later implemented and measured
result on the full release supervisor. It is not a proposal.

### Architecture changes that shipped

- Selective strict metadata parse, including configuration preflight.
- Borrowed `Value` projection with no stringify fallback.
- Raw payload-preserving permission rewrite.
- Exact native HTTP peek and frame boundaries.
- Quiescent large codec reset only at or above 64 KiB, plus clear of consumed
  large markers.
- Post-drain control and pending reclaim.
- Linux `malloc_trim` only after exceptional releases.
- Stack-backed poll file descriptors.
- One fallback macro removed 504 repeated lines.

Unchanged by design: 64 MiB protocol caps, demand-grown PTY queues, generic
driver/adapter seams, and global settings. No async runtime, cache, or private
fork was introduced.

### What the numbers mean

All MB figures remain decimal (1 MB = 1,000,000 bytes), supervisor-only, from
Linux `/proc` KiB × 1024 then ÷ 1e6. Child Codex processes are excluded.

The ≤5 MB target is **settled** RSS after large-message processing and pending
transmission finish. Transient **peak** still scales with legitimate whole-message
buffering: queued or stalled output can hold a payload-sized buffer. That peak is
not a universal bound under 5 MB. The 64 MiB message/frame ceilings are still
ceilings, not eager allocations.

Do not market the earlier isolated selective-parser prototype (~12.7× faster,
much lower RSS) as a production latency or memory claim. Production claims below
come from matched full-supervisor release measurements only. No live model call
or Codex version claim is made here.

### Matched five-sample medians

Five fresh-process catalog samples against baseline commit `145214b`, each side
compiled in an isolated temp tree, same fake fixture and workload, sequential
with invariant. Source artifact: `local://memory-comparison.json`.

| Build | Median settled RSS | Median peak RSS | Median CPU | Median wall |
|---|---:|---:|---:|---:|
| Baseline `145214b` | 122.974208 MB | 123.854848 MB | 0.15 s | 0.58532 s |
| Latest optimized | 2.666496 MB | 30.662656 MB | 0.10 s | 0.83265 s |

All five baseline samples failed the 5 MB settled threshold. All five optimized
samples passed.

Severe improvement versus that baseline: settled RSS about **97.8%** lower, peak
about **75.2%** lower. CPU was about **33%** lower in these matched samples.
**Wall time did not improve** in the latest comparison (0.83265 s vs 0.58532 s).
Wall includes fake Python/client startup, hash/parse work, and host load; do not
claim a wall-latency speedup. An older optimized sample reported CPU 0.07 s; do
not prefer that figure for final claims.

### Full workload table (implemented release supervisor)

| Workload | Settled MB | Peak MB |
|---|---:|---:|
| plain 13,992,054-byte catalog | 2.678784 | 30.654464 |
| `--repeat 2 --fragmented --stall` (3 catalogs) | 2.707456 | 30.961664 |
| `--resume --history --command-output --attachments --reorder` (large history, 4e6-char command output, 2 MiB text, 2 MiB attachment) | 2.727936 | 30.580736 |
| `--cycles 2` | 2.662400 → 2.666496 | 30.502912 |

Hibernated `--cycles 2` settled path: 2.658304 → 2.662400 MB. Exact target,
owned-child cleanup, and terminal restoration asserted. A separate PTY throwaway
with about 1.95 MB output settled at 4.730880 MB RSS, exit 0, terminal restored;
original demand-grown queues kept.

### Permanent verification commands

```sh
cargo build --release
python3 tests/memory_harness.py
python3 tests/memory_harness.py --repeat 2 --fragmented --stall
python3 tests/memory_harness.py --resume --history --command-output --attachments --reorder
python3 tests/memory_harness.py --cycles 2
```

### Limits and reviews

Parent gates for this memory work: 44 Rust tests, 15 PTY tests, release
build, `fmt` check, clippy `--all-targets -D warnings`, plugin syntax/assertions,
and the memory harness commands above including `--resume --history
--command-output --attachments --reorder` and `--cycles 2` with those large
payload flags. No live Codex/model calls. Rust-analyzer was absent on the
stable toolchain; compiler fallback only, no installation.

`ParserClosureReview` and `FinalTransportReview` approved with empty findings.
Fixture integrity now checks incoming history/output length and SHA, per-lifecycle
permissions/sandbox/attachments, required reordered unknown fields, and the
latest Idle diagnostic after all acknowledgements.
