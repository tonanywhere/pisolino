# Signal handlers are not restored after a supervisor run

## Context

pisolino catches `SIGCHLD`, `SIGWINCH`, `SIGTERM`, `SIGHUP`, `SIGINT`, and
`SIGQUIT` for the duration of a supervisor run so it can reap the client,
resize its PTY, and restore the terminal before exiting. The handlers are now
installed through signal-hook's safe API. Restoring the previous dispositions
would need `sigaction`, which rustix does not expose and nix exposes only as
`unsafe`.

## Decision

After a supervisor run ends, the six signals stay caught with no registered
actions. pisolino does not restore the dispositions that were in place before
the run.

`Signals` drops only at the end of `supervisor::run` and
`idle_screen::preview`, after the terminal is restored and the client is gone,
immediately before the process exits. An unsupervised launch installs no
handlers, and a launched client gets the default dispositions from `exec`.

## Consequences

No `unsafe` remains for signal handling. A caller that continued in the same
process after a supervisor run would see those six signals ignored; pisolino
exits instead of doing that.
