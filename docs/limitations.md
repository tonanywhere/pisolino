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
- **Herdr native restore may run agents outside pisolino.** Herdr's native
  agent restore may relaunch a reported agent without the wrapper, so a
  restored pane may be unsupervised. See
  [compatibility.md](compatibility.md#herdr-restore).
- **Herdr panes are non-login.** `pisolino-shell` ignores
  `shell_mode = "login"` and reads `.zshenv`/`.zshrc` (or `~/.bashrc`), not
  `.zprofile`, `.zlogin`, `~/.bash_profile`, or `~/.profile`. A system
  `/etc/zsh/zshenv` that sets or defaults `ZDOTDIR` can bypass the shim or
  make it source `$HOME` instead of the user's directory.
- **Unknown launch options are handled per agent.** Codex and OpenCode run the
  launch unsupervised. Claude, OMP, and Pi stay supervised but never hibernate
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
- **Some options run Codex unsupervised.** `--no-daemon`, `--add-dir`, and
  `--remote-auth-token-env` cannot work beside pisolino's `--remote`; Codex
  0.170.0 rejects them, so those launches run plain Codex, as typed, with no
  hibernation.
- **Piped stdin runs Codex unsupervised.** Piped input runs plain Codex with no
  hibernation; see
  [compatibility.md](compatibility.md#codex-command-handling).
- **A permission option runs Codex unsupervised on resume.** The 0.170.0 Codex
  client rejects a permission override on a resume over `--remote`, and the app
  server keeps the session's saved permissions instead. A supervised launch
  that resumes with one runs plain Codex, unsupervised; wakes replay no
  permission option and come back with the saved state. The option list is in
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

## Pi

- **Unknown options block hibernation.** Unknown long options followed by a
  value (or prompt) and unknown short options disable it. Pi itself rejects
  unknown options at launch.
- **`--no-session` is not supervised.** The session isn't saved, so it can't be
  resumed.

## OpenCode

- **Unknown options run unsupervised.** So do listed subcommands; see
  [compatibility.md](compatibility.md#opencode-adapter) for the reporter
  variables that also block supervision. Any other bare word is a project path
  and stays supervised.
- **`mini` and `--server` are unsupervised.** OpenCode 2's minimal interface and
  an external server URL are not the supervised TUI.
- **The home screen never hibernates.** Only a session with saved history can.
  An OpenCode 2 session ID it does not know opens the home screen, and a wake
  that lands there stays unknown instead of adopting another session.
- **An option added upstream runs unsupervised** until the adapter's option
  list is updated. The adapter does not probe the installed version; the
  reporter names its major instead.
- **An OpenCode upgrade during hibernation needs a relaunch.** The saved
  session and options are for the major that wrote them. If `opencode` changes
  major while a session is hibernated, relaunch the command and resume by
  hand; pisolino does not migrate between majors.
- **OpenCode 2 default mode needs port 49374.** Its shared background service
  listens there unless `service set port` changed it. If another program holds
  the port, OpenCode 2 fails before drawing the TUI. That is upstream behavior;
  pisolino does not route around it.

Details and hibernation blockers are in [compatibility.md](compatibility.md).
