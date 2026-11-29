# Shellsavers

A shellsaver is the idle screen pisolino shows while a session is hibernated.
This page is the reference for choosing one, preparing its requirements, and
fixing it when it does not run.

## Choose one

| Name | Needs | Wakes on |
| --- | --- | --- |
| `static` (default) | nothing; pisolino draws it | Enter, Space, or a printable key |
| `aquarium`, `logo`, `hermit`, `party` | `zsh` and an Oh My Zsh checkout | any key |
| `cmatrix` | the `cmatrix` program on `PATH` | Enter, Space, or a printable key |

Check which ones this machine can run, then save a choice:

```zsh
pisolino shellsaver list
pisolino shellsaver set aquarium
```

`list` prints one line per shellsaver: `ready`, or what it still needs. A `*`
marks the selected one. `set` writes `~/.config/pisolino/config.toml` and
applies to every later run.

## Prepare the requirements

### Oh My Zsh scenes

`aquarium`, `logo`, `hermit`, and `party` run `tools/shellsaver.zsh` from an Oh
My Zsh checkout: <https://github.com/ohmyzsh/ohmyzsh>.

- **Oh My Zsh already installed:** nothing to do. The Zsh shell wrapper exports
  `PISOLINO_SHELLSAVER_ROOT` from `$ZSH` when it is unset.
- **Otherwise:** clone Oh My Zsh anywhere and point pisolino at it:

  ```zsh
  git clone --depth 1 https://github.com/ohmyzsh/ohmyzsh.git ~/ohmyzsh
  export PISOLINO_SHELLSAVER_ROOT="$HOME/ohmyzsh"
  ```

  Put the `export` in `~/.zshrc`, above this line:

  ```zsh
  eval "$(pisolino init zsh)"
  ```

  You do not need to switch your shell framework to Oh My Zsh.

The binary reads the root from `--zsh-root DIR`, then
`PISOLINO_SHELLSAVER_ROOT`, then `$ZSH`. Check the checkout:

```zsh
test -f "${PISOLINO_SHELLSAVER_ROOT:-$ZSH}/tools/shellsaver.zsh" && print -r -- found
```

### cmatrix

Install it with your package manager:

```bash
sudo apt install cmatrix
```

Then confirm it reports `ready`:

```zsh
pisolino shellsaver list
```

## Try one without a session

```zsh
pisolino shellsaver preview cmatrix
pisolino shellsaver preview aquarium --zsh-root ~/.oh-my-zsh
```

The preview takes over the terminal and ends when the shellsaver does: any key
for an Oh My Zsh scene, a wake key or Ctrl-C for `cmatrix`, and Enter, Space,
or a printable key on `static` (Ctrl-C also ends it). A shellsaver that exits
on its own ends the preview without the hibernation fallback message. Usage and
readiness errors print the reason and exit with status 2; failures after
startup, such as no interactive terminal or a shellsaver that cannot start,
exit with status 1.

## Selection and precedence

The choice comes from, highest first:

1. `--shellsaver NAME`
2. `PISOLINO_SHELLSAVER`
3. `shellsaver = "<name>"` in `~/.config/pisolino/config.toml`
4. `static`

An empty variable counts as unset. `~` comes from `HOME`; `XDG_CONFIG_HOME` is
not read. A missing or empty config file is fine, and `pisolino shellsaver set`
creates `~/.config/pisolino/` when needed and leaves other keys alone. An
unknown name fails and leaves the file unchanged.

One run only:

```zsh
PISOLINO_SHELLSAVER=logo codex
```

An invalid value fails with its source in front of the error, such as
`PISOLINO_SHELLSAVER: unknown shellsaver` or the config file path.
`pisolino shellsaver list` warns instead of failing. Old boolean-ish values are
rejected: use `static` instead of `false`, `no`, or `0`, and a scene name or
`cmatrix` instead of `true`, `yes`, or `1`.

## When a shellsaver cannot run

pisolino resolves the choice once at launch. If the chosen shellsaver is not
ready, it prints the reason at launch and uses the static idle message instead
of failing. A shellsaver that exits without waking the session also falls back
to the static message, which names the cause.

| You see | Do this |
| --- | --- |
| `needs an Oh My Zsh root with tools/shellsaver.zsh` | Set `PISOLINO_SHELLSAVER_ROOT` or `--zsh-root`; see [Oh My Zsh scenes](#oh-my-zsh-scenes) |
| `needs tools/shellsaver.zsh in the root` | The root exists but is not an Oh My Zsh checkout; fix the path |
| `needs cmatrix on PATH` | Install `cmatrix` |
| Plain screen after choosing a scene | Run `pisolino shellsaver list` (see [Choose one](#choose-one)) and read the line for that name |

Force the plain screen deliberately:

```zsh
PISOLINO_SHELLSAVER=static codex
```

## Wake keys

Which keys wake a hibernated session, and why Ctrl-C exits instead, are in
[usage.md](usage.md#wake-a-hibernated-session).
