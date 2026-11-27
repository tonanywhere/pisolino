# General limitations

- **Start sessions from the terminal.** Pisolino only supervises clients it
  launches itself, through the shell wrapper for an agent on `PATH`. It can't
  adopt a client that is already running, or one started from an IDE, another
  tool, or a GUI.
- **No hibernation before the first saved turn.** A new empty conversation
  never hibernates, because there is nothing to resume yet.
- **Unknown state blocks hibernation.** The session stays open rather than
  risk interrupting live work.
- **Wrappers need agents on `PATH` at load.** An agent added to `PATH` after
  the shell starts isn't wrapped until you start a new shell.
- **Unknown launch options may disable hibernation.** An option the adapter
  doesn't recognize either runs the agent unsupervised (opencode) or keeps it
  supervised but never hibernates it (OMP, pi, Claude). Codex passes them to
  Codex.

# Per agent limitations

## Codex

- **Multiple workspace roots block hibernation.** The session stays open
  because pisolino can't tell which root applies.
- **Complex config profiles fall back to the shared server.** A profile with
  tables, arrays, or multi-line strings is not forwarded exactly, so Codex's own
  layering applies.
- **Herdr restores Codex only after a prompt in that pane.** Herdr learns the
  Codex session at the first turn, so a resumed or new conversation with no
  prompt sent yet is not restored after a Herdr restart.
- **No-profile Codex panes may not be restored by Herdr.** They share one
  app server bound to the pane that started it, so other panes' sessions are
  reported to that pane. A `-p` profile launch gets its own server and
  restores.
- **`--no-daemon` doesn't work under pisolino.** Pisolino connects Codex with
  `--remote`, which Codex rejects together with `--no-daemon`, so the launch
  fails with "Codex client failed".

## Claude

- **Some options disable hibernation.** `--settings`, `--bare`, `--safe-mode`,
  `--worktree`, `--remote-control`, and unknown options with a separate value
  keep the session supervised but never hibernate it.
- **An interrupted turn blocks hibernation.** Esc fires no hook, so the session
  stays busy until the next completed turn.
- **Compaction is not tracked.** An idle timer that expires mid-compaction is
  guarded only by the transcript-age check.
- **`/resume` across worktrees may not be found.** If the session can't be
  located, the launch never hibernates.

## OMP

- **No `/fork` or `/restart`.** Pisolino does not support these in-session
  commands.
- **Unknown long options block hibernation.** This covers unknown long options
  with a separate value and built-in options shadowed by an extension, such as
  `--plan`.
- **Some work is not a blocker.** Foreground `!` commands, foreground Python
  execution, and hidden scheduled work don't keep the session open.

## pi

- **Unknown options block hibernation.** Unknown long options with a separate
  value and unknown short options disable it; pi also rejects unknown short
  options at launch.
- **`--no-session` is not supervised.** An ephemeral session can never be
  resumed.

## opencode

- **Unknown options and subcommands run unsupervised.** This also applies when
  `OPENCODE_TUI_CONFIG` or `OPENCODE_PURE` is already set.
- **The home screen never hibernates.** Only a session with saved history can.
- **Tracks opencode 1.19.6.** An option added upstream is a passthrough until
  the adapter is updated.

Details and hibernation blockers are in [compatibility.md](compatibility.md).
