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

## 3. Enable the plugin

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

## 4. Verify

```zsh
zsh -ic 'whence -w codex omp'
```

Expected output:

```text
codex: function
omp: function
```

```zsh
zsh -ic 'test -x "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino/target/release/pisolino" && print -r -- binary-ok'
```

Expected output: `binary-ok`.

## Update an existing install

The wrapper runs the checkout's `target/release/pisolino`, so pulling or
merging needs a rebuild. See
[development.md](development.md#rebuild-an-installed-checkout).

## Uninstall

```zsh
unlink "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

Then EDIT `~/.zshrc` and remove `pisolino` from `plugins=(...)`.
