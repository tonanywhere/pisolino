# Shellsavers

A shellsaver is the screen you see while a session sleeps.

## Choose one

| Name | Needs | Pauses when unfocused |
| --- | --- | --- |
| `rmatrix` (default) | nothing | yes |
| `static` | nothing | no |
| `aquarium`, `logo`, `hermit`, `party` | Zsh and [Oh My Zsh](https://github.com/ohmyzsh/ohmyzsh) files | no |
| `cmatrix` | the `cmatrix` program | yes |

`rmatrix` is a matrix rain built into pisolino; it looks like `cmatrix` and
needs no extra program. `static` prints the plain idle message and is also the
fallback when another shellsaver cannot start.

See which ones work on your machine, then pick one:

```zsh
pisolino shellsaver list
```

```zsh
pisolino shellsaver set aquarium
```

Each line of `list` says `ready` or what is missing. A `*` marks the
shellsaver in use.

## Set up

### aquarium, logo, hermit, party

If you use Oh My Zsh, there is nothing to do.

If not, download it and tell pisolino where it is:

```zsh
git clone --depth 1 https://github.com/ohmyzsh/ohmyzsh.git ~/ohmyzsh
```

Then add this to `~/.zshrc`:

```zsh
export PISOLINO_SHELLSAVER_ROOT="$HOME/ohmyzsh"
```

You do not need to switch to Oh My Zsh to use these.

### cmatrix

```bash
sudo apt install cmatrix
```

## Try one

```zsh
pisolino shellsaver preview cmatrix
```

```zsh
pisolino shellsaver preview rmatrix
```

Press a key to end the preview.

## Use one for a single run

```zsh
PISOLINO_SHELLSAVER=logo codex
```

## If you see a plain screen

The shellsaver you chose, or the default `rmatrix` if you never chose one,
could not start, so pisolino used the plain one.
Run `pisolino shellsaver list` and check the line for your choice:

| It says | Do this |
| --- | --- |
| needs an Oh My Zsh root | Follow [Set up](#aquarium-logo-hermit-party) |
| needs `cmatrix` on `PATH` | Install `cmatrix` |
| needs /proc/self/exe | Mount `/proc`; it is normally mounted on Linux |

To use the plain screen on purpose:

```zsh
pisolino shellsaver set static
```

## Pauses when you look away

`rmatrix` and `cmatrix` stop while their terminal is not focused and continue
when it is. The session stays hibernated; nothing is woken or resumed. A
window that loses focus while the shellsaver runs freezes, and a resize waits
until focus returns. A terminal that reports focus only when it changes, such
as xterm, keeps animating if it was already unfocused when hibernation began,
until its next focus change.

This uses terminal focus reporting. Most terminals send it; tmux needs
`set -g focus-events on` in `~/.tmux.conf`, and Herdr needs no setting. A
terminal or multiplexer that sends no focus reports keeps animating as
before. The Oh My Zsh scenes (`aquarium`, `logo`, `hermit`, `party`) and
`static` never pause.

To keep `rmatrix` or `cmatrix` animating while the terminal is unfocused, add
this to `~/.config/pisolino/config.toml`:

```toml
pause_when_unfocused = false
```

The default is `true`; the key is defined in
[configuration.md](configuration.md#settings).

## Advanced

pisolino picks the shellsaver from the first of these that is set:

1. `--shellsaver NAME`
2. the `PISOLINO_SHELLSAVER` environment variable
3. the choice saved by `pisolino shellsaver set` in
   `~/.config/pisolino/config.toml`
4. `rmatrix`

The Oh My Zsh folder comes from `--zsh-root DIR`, then
`PISOLINO_SHELLSAVER_ROOT`, then `ZSH`.

Which keys wake a sleeping session is in
[usage.md](usage.md#wake-a-hibernated-session).
