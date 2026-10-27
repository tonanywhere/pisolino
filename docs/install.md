# Install

## Prerequisites

- Linux with Zsh 5.9 and an Oh My Zsh checkout (`$ZSH` points at it).
- Rust and Cargo, to build the release binary once.
- Optional: `tools/shellsaver.zsh` inside `$ZSH` for the animated idle screen.

Run every command below from the pisolino repository root.

## 1. Build the helper

```zsh
cargo build --release && test -x target/release/pisolino
```

`test` succeeds quietly; a failure stops before the link step.

## 2. Link the plugin

The link target must be absolute. `$PWD` is absolute only if you are in the
repository root.

```zsh
# EDIT: run from the pisolino repository root
ln -s "$PWD" "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

If the destination already exists, remove the stale link first:

```zsh
unlink "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

`unlink` removes only the symlink, never the repository.

## 3. Link the helper

The wrappers run `pisolino` from `PATH`. Link the release binary into a
directory already on your `PATH`, normally `~/.local/bin`:

```zsh
# EDIT: run from the pisolino repository root
ln -sf "$PWD/target/release/pisolino" ~/.local/bin/pisolino
```

The link follows the target path, so a later `cargo build --release` replaces
the binary without a re-link.

## 4. Enable the plugin

EDIT `~/.zshrc`: add `pisolino` to the existing `plugins=(...)` list. Keep the
entries already there.

```zsh
plugins=(... pisolino)
```

Start a new shell:

```zsh
exec zsh
```

The plugin compiles nothing and starts no supervisor during shell startup.

## 5. Verify

```zsh
zsh -ic 'whence -w codex omp claude'
```

Expected output:

```text
codex: function
omp: function
claude: function
```

```zsh
zsh -ic 'whence -p pisolino'
```

Expected output: the link you created, such as `/home/YOU/.local/bin/pisolino`.

## Update an existing install

The wrappers run `pisolino` from `PATH`, so a rebuild is enough when the link
still points at the checkout. See
[development.md](development.md#rebuild-an-installed-checkout).

## Uninstall

```zsh
unlink "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

Then EDIT `~/.zshrc` and remove `pisolino` from `plugins=(...)`.
