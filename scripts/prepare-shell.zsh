#!/usr/bin/env zsh
# Usage: source /path/to/worktree/scripts/prepare-shell.zsh
# Builds the release binary and points this shell at it for manual testing.

if [[ ":${ZSH_EVAL_CONTEXT}:" != *:file:* ]]; then
  print -u2 -- "pisolino: source this script: source /path/to/worktree/scripts/prepare-shell.zsh"
  exit 1
fi

function {
  # Keep this file's options local; the caller's shell must survive failed commands.
  emulate -L zsh
  set -eu

  local worktree="${1:A:h:h}"
  local binary="$worktree/target/release/pisolino"

  command cargo build --release --manifest-path "$worktree/Cargo.toml" || return

  source "$worktree/pisolino.plugin.zsh" || return
  export PISOLINO_BIN="$binary"
  export PISOLINO_MINUTES=0.2
  path=("$worktree/target/release" ${path:#"$worktree/target/release"})

  print -r -- "pisolino: prepared this shell"
  print -r -- "  binary: $PISOLINO_BIN"
  print -r -- "  pisolino: $worktree/target/release/pisolino"
  print -r -- "  idle timeout: $PISOLINO_MINUTES minutes (12 seconds)"
} "${(%):-%N}"
