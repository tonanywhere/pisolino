# Install

## Prerequisites

- Linux with Zsh 5.9 and an Oh My Zsh checkout (`$ZSH` points at it).
- Rust and Cargo, to build the release binary.
- Optional: [`just`](https://github.com/casey/just) for the `build` and `install` recipes.
- Optional: `tools/shellsaver.zsh` inside `$ZSH` for the animated idle screen.

Run every command below from the pisolino repository root.

## 1. Build the helper

```zsh
just build
```

Alternatively, run `cargo build --release && test -x target/release/pisolino`.

## 2. Install the helper

The wrappers run `pisolino` from `PATH`. Install a copy into `~/.cargo/bin`

```zsh
just install
```

Alternatively, run `cargo install --path . --locked --force`.

Rebuilding does not update the installed copy. Rerun `just install` to pick up
changes.

## 3. Link the plugin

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
zsh -ic 'whence -w codex omp claude opencode'
```

Expected output:

```text
codex: function
omp: function
claude: function
opencode: function
```

```zsh
zsh -ic 'whence -p pisolino'
```

Expected output: the installed binary, such as `/home/YOU/.cargo/bin/pisolino`.

## Update an existing install

Rerun `just install` after pulling or changing the code. See
[development.md](development.md#rebuild-and-reinstall).

## Uninstall

```zsh
unlink "${ZSH_CUSTOM:-$ZSH/custom}/plugins/pisolino"
```

Then EDIT `~/.zshrc` and remove `pisolino` from `plugins=(...)`, and remove the
installed helper:

```zsh
cargo uninstall pisolino
```
