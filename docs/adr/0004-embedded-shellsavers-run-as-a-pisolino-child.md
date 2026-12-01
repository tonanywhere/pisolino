# Embedded shellsavers run as a pisolino child

## Context

An embedded shellsaver is drawn by code inside the pisolino binary. `rmatrix`
is the first one. The idle-screen runner in `src/idle_screen.rs` already starts
a resolved `IdleScreen::Program`, watches the terminal and signals, terminates
the child on wake or exit, falls back to `static` when it ends on its own, and
restores the terminal afterwards.

Drawing in the supervisor process instead would put the animation on the event
loop that also reads wake keys and handles signals, and would make
`src/idle_screen.rs` and `IdleScreen` aware of a second drawing path.

## Decision

An embedded shellsaver is one `Shellsaver::Embedded` carrying a name and a
draw function. `resolve` turns it into `IdleScreen::Program` with
`InputMode::DrawOnly` and the command `/proc/self/exe __shellsaver <name>`.
`src/main.rs` dispatches the hidden `__shellsaver` argument after the adapters'
reporter arguments and before every user-facing command, looks the name up
through the shellsaver table, and exits 2 with
`pisolino: unknown embedded shellsaver` for a missing, unknown, or non-embedded
name. The dispatch is generic: `main.rs` never names an embedded shellsaver.

`/proc/self/exe` names the running executable and still works after the
binary's file is deleted, unlike `std::env::current_exe()`, which then reports
a path with ` (deleted)` appended. Readiness is `Ready` while `/proc/self/exe`
exists.

## Consequences

The idle-screen runner is unchanged, and an embedded shellsaver inherits its
process isolation, shutdown, fallback, and terminal restoration. It also
inherits the supervisor's non-blocking stdout, so it must wait for the terminal
to accept output instead of exiting on `WouldBlock`.

Each embedded shellsaver is a separate process, with the RSS and CPU of a small
Rust program. `rmatrix` measures below `cmatrix` at 120x40 and 240x60.

Adding an embedded shellsaver adds one `src/shellsaver/<name>.rs` exporting
`SHELLSAVER`; `build.rs` discovers it and no list changes. The binary must keep
the hidden argument working, because the setting stores only a name and the
resolved command is built from it.
