# Draw-only shellsavers pause while the terminal is unfocused

## Context

An animated shellsaver runs for as long as the session is hibernated. A user
who leaves many hibernated terminals open pays for every animation even when
none is visible. Terminals can report focus changes as `ESC [ I` and
`ESC [ O`, but only when focus reporting is enabled and only when the terminal
or multiplexer implements it.

Only draw-only shellsavers are candidates. pisolino reads the keys for them
and gives them `/dev/null` as stdin. An own-keys shellsaver reads the terminal
itself, so a focus report would arrive as user input; `resolve` hard-codes
draw-only for embedded shellsavers, so an embedded shellsaver that wants its
own keys would need an input field on `Embedded` first.

## Decision

While a draw-only shellsaver (external `cmatrix` or embedded `rmatrix`) runs,
pisolino enables terminal focus reporting before spawning it and disables it
on every exit path, including a failed spawn. Raw mode starts before focus
reporting is enabled, so the terminal's first report is never echoed. A
focus-out report stops the shellsaver process with `SIGSTOP`; a focus-in
report continues it with `SIGCONT`. The loop starts in the running state
because terminals do not reliably report their current focus when the mode is
enabled.

The idle loop reports focus from the input it already reads and drops, not
from a separate reader. Focus reports never wake the session. Termination
sends `SIGCONT` immediately after `SIGTERM`, so a wake key or Ctrl-C while the
shellsaver is stopped ends it without waiting for the one-second `SIGKILL`
timeout.

Own-keys shellsavers and the static shellsaver never enable focus reporting.
Embedded shellsavers inherit the pause because they run through the same
draw-only runner. `shellsaver preview` does too, because it uses that runner.

## Consequences

A stopped shellsaver uses no CPU and keeps its session hibernated; focus
returning resumes the animation where it stopped. A terminal that reports
focus only when it changes, such as xterm, keeps animating if it was already
unfocused when hibernation began, until its next focus change. A terminal
that sends no focus reports keeps animating. A window that loses focus while
the shellsaver runs freezes, even if it is still visible. A resize while
stopped stays pending until focus returns, when the shellsaver redraws.

The pause is on by default; `pause_when_unfocused = false` in
`~/.config/pisolino/config.toml` turns it off. There is no environment
variable or flag for it.
