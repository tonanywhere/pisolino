# Test suites

Run every command from the repository root. Build the release binary first:

```zsh
cargo build --release
```

Python is used only by test fixtures. They use the standard library and a fake
Codex service; no live model calls happen unless you run the live test below.

## Shellsaver discovery

Shellsaver tests need an Oh My Zsh checkout with `tools/shellsaver.zsh`. The
scripts use `PISOLINO_SHELLSAVER_ROOT` or `ZSH` when set. Otherwise they check
`../ohmyzsh/`, then `~/.oh-my-zsh/`.

To use another checkout:

```zsh
# EDIT: path to your Oh My Zsh checkout
PISOLINO_SHELLSAVER_ROOT=/path/to/ohmyzsh python3 tests/pty_harness.py
```

The same variable applies to `sh scripts/verify.sh`.

## Terminal lifecycle tests

```zsh
python3 tests/pty_harness.py
```

Covers terminal restoration and owned-process cleanup with a fake Codex
fixture.

## Memory harness

Run the default scenario:

```zsh
python3 tests/memory_harness.py
```

Run one extra scenario per command; these are alternatives, not a sequence:

```zsh
python3 tests/memory_harness.py --repeat 2 --fragmented --stall
```

```zsh
python3 tests/memory_harness.py --resume --history --command-output --attachments --reorder
```

```zsh
python3 tests/memory_harness.py --cycles 2
```

| Option | Meaning |
| --- | --- |
| `--repeat N` | Catalog messages sent per client lifecycle (default 1). |
| `--cycles N` | Workload/hibernate cycles; `0` keeps the one-shot default. |
| `--fragmented` | Fragment catalogs and interleave ping frames. |
| `--stall` | Pause client reads while a second catalog is sent. |
| `--resume` | Exercise the resume path. |
| `--history` | Include a large resumed thread history. |
| `--command-output` | Include large command completion output. |
| `--attachments` | Send initial attachment fields and verify permissions. |
| `--reorder` | Send the initial request with arbitrary field ordering. |

Target: at most 5 MB settled RSS after a large protocol payload finishes and
pending output drains. Memory is read from Linux `/proc` in decimal MB
(1 MB = 1,000,000 bytes) and excludes Codex child processes. A transient peak
can still match a legitimate buffered payload. Measurements and method:
[verification/2026-10-14-memory-performance-audit.md](verification/2026-10-14-memory-performance-audit.md).

## Live Codex tests

**STOP: this creates a real conversation and sends model requests.** It does not
accept folder-trust prompts automatically.

```zsh
python3 tests/live_codex.py
```

The test sends one minimal turn using `gpt-5.6-luna` and always enables state-only
diagnostics to track the session ID.

Verify an already saved test conversation without another model request:

```zsh
# EDIT: session ID printed by the previous run
python3 tests/live_codex.py --resume SESSION_ID
```

Options:

| Option | Effect |
| --- | --- |
| `--cwd /already/trusted/directory` | Run against a trusted directory other than the current one. |
| `--turn` | Request another minimal turn. |
| `--shellsaver` | Exercise the real Shellsaver wake path. |
| `--minutes .05` | Use a three-second idle timer for a saved-session test. |

`PISOLINO_DEBUG=1` enables the same diagnostics for a manual helper run.

Observed memory and CPU numbers: [verification/pisolino.md](verification/pisolino.md).
