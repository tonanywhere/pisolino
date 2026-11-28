# Daily use

## Start a supervised session

Pick one; these are alternatives, not a sequence:

```zsh
codex
```

```zsh
omp
```

```zsh
pi
```

```zsh
claude
```

```zsh
opencode
```

All five wrappers preserve the agent's normal interactive TUI and accept its
normal arguments. A wrapper passes only the agent name and your arguments;
settings reach the binary through the environment
(see [configuration.md](configuration.md)).

## Run without supervision

The shell wrappers define shell functions, so the agent's own binary is one
`command` away:

```zsh
command codex
```

All five agents work the same way. That launch has no idle timer, hibernation,
wake, or resume hint, and applies only to that invocation. To keep an agent
unsupervised in every shell, list it in `PISOLINO_DISABLED_AGENTS`; see
[configuration.md](configuration.md#settings).

## Resume a saved session

Codex:

```zsh
codex resume
```

```zsh
codex resume SESSION_ID
```

OMP:

```zsh
omp --continue
```

```zsh
omp --resume
```

```zsh
omp --resume SESSION_ID
```

```zsh
omp -r SESSION_ID
```

pi:

```zsh
pi --continue
```

```zsh
pi --resume
```

```zsh
pi --session SESSION_FILE
```

Claude:

```zsh
claude --resume
```

```zsh
claude --resume SESSION_ID
```

opencode:

```zsh
opencode --continue
```

```zsh
opencode --session SESSION_ID
```

```zsh
opencode -s SESSION_ID
```

Bare `codex resume` stays supervised through Codex's picker until you select a
saved session. A `/resume` switch inside any TUI also stays supervised;
hibernation and wake then target the newly selected exact session ID.

## Before hibernation can happen

All of these must hold:

- The idle timer duration is greater than zero.
- The supervisor has seen a completed turn or an existing saved session.
  It never submits a prompt for you.
- The session is idle and saved, with no active turn, approval, input request,
  background work, or running command. Unknown state also blocks hibernation.

See [hibernation.md](hibernation.md) for how the decision works and
[compatibility.md](compatibility.md#hibernation-blockers) for the full list.

## Wake a hibernated session

With `static` and `cmatrix`, pisolino reads the keys: press Enter, Space, or any
printable key (a lone Esc also wakes). Escape sequences such as arrows, function
keys, terminal reports, and mouse reports do not wake. The Oh My Zsh scenes
(`aquarium`, `logo`, `hermit`, `party`) read their own keys and wake on any key.
Resizes and tab switches never wake. The exact session is relaunched and the
wake key is consumed.

- Unsent text may be discarded.
- Ctrl-C on the idle screen exits the supervisor instead of waking. This holds
  on the `static` shellsaver and on every other shellsaver.
- Input typed before the shutdown request reaches the client cancels only that
  client's shutdown request. Input after the request is delivered cannot revoke
  it. For Codex and Claude, a client that ignores the shutdown request ends the
  supervisor run after five seconds. For OMP, pi, and opencode, a client that
  does not accept the request in time cancels hibernation and stays supervised;
  input that arrives during a shutdown request is held and becomes the wake key.

## Try shellsavers

List every built-in shellsaver and whether this machine can run it:

```zsh
pisolino shellsaver list
```

Each line names one shellsaver and says `ready`, or what it needs, such as
`needs cmatrix on PATH`. A `*` marks the selected one (`PISOLINO_SHELLSAVER` or
the saved config-file choice). An invalid selected name prints a warning and
marks nothing; the list still exits 0.

Save a choice for later runs:

```zsh
pisolino shellsaver set cmatrix
```

This writes `~/.config/pisolino/config.toml` and leaves other keys alone. A
shell that exports `PISOLINO_SHELLSAVER` still overrides the saved choice; see
[configuration.md](configuration.md#settings) for the file and precedence.

Watch one without starting a client:

```zsh
pisolino shellsaver preview cmatrix
```

The shellsaver takes over the terminal and the preview ends when the shellsaver
does: any key for an Oh My Zsh scene, a wake key or Ctrl-C for `cmatrix`, and
Enter, Space, or a printable key on `static` (Ctrl-C also ends it). A
shellsaver that exits on its own ends the preview without the hibernation
fallback message. Usage and readiness errors print the reason and exit with
status 2; failures after startup, such as no interactive terminal or a
shellsaver that cannot start, exit with status 1. The Oh My Zsh root option
works here too:

```zsh
pisolino shellsaver preview aquarium --zsh-root ~/.oh-my-zsh
```

## Read the resume hint

After a normal exit with a confirmed saved session, each agent gets a `Resume
this session with` line followed by one shell-quoted command: `codex resume ...`
for Codex, `omp --resume ...` or `claude --resume ...` for OMP and Claude,
`pi '--session' ...` for pi, and the opencode session command (see
[compatibility.md](compatibility.md#opencode-adapter) for its exact form). They
appear after terminal restoration; a session without saved history or without a
confirmed session ID prints no hint.

Ctrl-C from the idle screen replaces the wake message with that same final
command.

## Check the version

```zsh
pisolino -v
```

Prints `pisolino@VERSION` from the build. `-V`, `-version`, and `--version` do
the same. Supervisor flags end at `--`, so `codex -V` and `omp -v` print the
agent's version. An unknown supervisor word prints `unknown command`, an
unknown flag prints `unknown option`; both follow with the usage text and exit
with status 2 without starting a client.

## Change settings for one launch

Settings are read when the launch starts. Set them before launching; see
[configuration.md](configuration.md).

## Test a local build in the current shell

See [development.md](development.md#test-a-local-build-in-this-shell).
