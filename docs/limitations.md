# General limitations

- **Pisolino supervises only clients it launches.** Launch the agent through the
  shell wrapper, or call `pisolino -- <agent>` yourself. A bare binary, a
  script, or a fork or subagent an agent opens itself runs unsupervised and
  can't be adopted.
  Supervision needs stdin and stdout on a terminal.
- **No hibernation before the first saved turn.** A session without saved
  history never hibernates, because there is nothing to resume yet.
- **Unknown state blocks hibernation.** The session stays open rather than
  risk cutting off live work. Returning to idle resets the idle timer.
- **Wrappers need agents on `PATH` at load.** An agent added to `PATH` after
  the shell starts isn't wrapped until you start a new shell.
- **Unknown launch options are handled per agent.** Codex and opencode run the
  launch unsupervised. Claude, OMP, and pi stay supervised but never hibernate
  when an unknown short flag or an unknown `--option value` pair is present.
  See [compatibility.md](compatibility.md#codex-command-handling) for the Codex
  rule.

# Per agent limitations

## Codex

- **Multiple workspace roots block hibernation.** This counts roots from the
  config's `workspace_roots` and from the thread's environments; a
  multi-root config blocks every session under it.
- **Complex config profiles use the shared server.** A profile with tables,
  arrays, inline tables, or multi-line strings, or one that is missing or
  unreadable, is not forwarded to an owned server. The shared server does not
  apply the profile.
- **Herdr restores Codex only after a prompt in that pane.** Herdr learns the
  Codex session at the first turn, so a resumed or new session with no
  prompt sent yet is not restored after a Herdr restart.
- **No-profile Codex panes may not be restored by Herdr.** They share a single
  server bound to the pane that started it, so other panes' sessions are
  reported to that pane. A `-p` profile launch gets its own server and
  restores.
- **Some options conflict with pisolino's `--remote`.** Codex 0.170.0 rejects
  `--no-daemon` ("cannot be used with --remote"), `--add-dir` ("not supported
  with --remote"), and `--remote-auth-token-env` (it requires a `wss://` or
  loopback `ws://` remote), so the launch fails with "Codex client failed".
  Run the agent without pisolino when you need one of them.
- **A non-TTY stdin stops the launch.** Codex can't run piped stdin
  unsupervised, so pisolino exits with "run in an interactive terminal". Use
  `codex exec` or another non-interactive command for piped work.
- **A permission option fails a supervised resume.** Codex 0.170.0 rejects a
  permission override on a resume over `--remote`, so
  `codex resume <id> --yolo` fails at launch and a hibernated session with one
  fails its wake with `Codex client failed`; the printed resume command omits
  `--remote` and works. The option list is in
  [compatibility.md](compatibility.md#codex-command-handling).

## Claude

- **Some launches never hibernate.** `--worktree`, `--remote-control`,
  `--environment`, `--channels`, unknown short flags, and unknown long options
  followed by a value or prompt cannot be replayed. A user-supplied `--settings`
  replaces pisolino's hooks, so no turn is observed.
- **An interrupted turn may block hibernation.** If Esc produces no `Stop`
  hook, the session stays busy until the next completed turn. Not verified.
- **Compaction is not tracked.** An idle timer that expires during a compaction
  that emits no turn events is guarded only by the 10 s transcript-age check.
- **`/resume` across worktrees.** Claude reports a transcript path that does not
  exist; pisolino finds the real file by session ID. If none is found, the
  launch never hibernates.

## OMP

- **Separate-token options block hibernation.** Any built-in option with a
  separate value (`--model opus`, `--plan x`) or a valueless built-in followed
  by a prompt, plus unknown long options with a separate value and
  `--extension`/`--hook`/`--trusted-extension` paths, disables it. Use the
  inline form (`--model=opus`) to keep hibernation.
- **Hibernation ends a running `!` command.** Foreground `!` commands don't
  keep the session open.

## pi

- **Unknown options block hibernation.** Unknown long options followed by a
  value (or prompt) and unknown short options disable it. pi itself rejects
  unknown options at launch.
- **`--no-session` is not supervised.** The session isn't saved, so it can't be
  resumed.

## opencode

- **Unknown options run unsupervised.** So do listed subcommands, and any
  launch when `OPENCODE_TUI_CONFIG` or `OPENCODE_PURE` is set. Any other bare
  word is a project path and stays supervised.
- **The home screen never hibernates.** Only a session with saved history can.
- **An option added upstream runs unsupervised** until the adapter's option
  list is updated. The adapter does not check the opencode version.

Details and hibernation blockers are in [compatibility.md](compatibility.md).
