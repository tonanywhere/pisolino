# Inject both OpenCode reporters on every launch

## Context

OpenCode 1 loads TUI plugins from `OPENCODE_TUI_CONFIG`, a JSON file whose
`plugin` array names plugin files. OpenCode 2 has no `OPENCODE_TUI_CONFIG`; it
loads a plugin directory from `OPENCODE_CLI_CONFIG_CONTENT`, a JSON string
deep-merged over `cli.json`, and reads `<dir>/tui.ts`. Neither major reads the
other's variable, and OpenCode 1's `--version` takes 1.2–2.9 s, so probing the
installed major before every launch and wake would delay every run.

The two majors also disagree about plugin shape and host API: v1 exports
`{ id, tui }`, reads routes from `api.route`, aggregates
`client.session.status()`, and exits through the keymap command `app.exit`; v2
exports `{ id, setup }`, reads `ctx.ui.router.current()`,
`client.session.active()`, and exits through `ctx.renderer.destroy()` because
`app.exit` is disabled while the prompt holds a draft.

`OPENCODE_CLI_CONFIG_CONTENT` replaces the `plugins` array rather than
appending, and OpenCode discards the whole overlay when any field fails its
schema.

## Decision

Every supervised launch injects both reporters: v1 keeps its temporary
`OPENCODE_TUI_CONFIG`, and v2 gets an `OPENCODE_CLI_CONFIG_CONTENT` overlay
containing only `plugins` — the user's `cli.json` entries verbatim except
relative paths made absolute, then the injected reporter directory.

Each reporter sends its major in every state snapshot. Confirmed idle requires
a known major, and a reporter whose major conflicts with the previous one
leaves state unknown.

A user-set `OPENCODE_TUI_CONFIG`, `OPENCODE_PURE`, or
`OPENCODE_CLI_CONFIG_CONTENT` makes the launch unsupervised. Pisolino does not
merge into a variable it did not compose.

Launch classification uses the union of the two majors' option and subcommand
tables. Resume replays only options the reported major accepts; an option the
major rejects blocks hibernation instead of producing a failed resume.

## Consequences

One launch path covers both majors, with no version probe and no cache
invalidation when the binary changes. A user `cli.json` keeps its explicit
plugins. If that file exists but cannot be read or parsed, the overlay holds
only the reporter, so that launch runs without the user's own plugin entries;
pisolino does not guess at a malformed file.

The adapter carries the union of both option tables, so it must grow when
either major adds a root option. A launch cannot mix features from both
majors: the reporter's major decides the replay set. An upgrade between
hibernation and wake stays unsupported; the user relaunches and resumes by
hand.
