# List recipes with `just`.
default:
    @just --list

# Build the release binary in target/ (for PISOLINO_BIN testing).
build:
    cargo build --release
    test -x target/release/pisolino

# Install the release binary to ~/.cargo/bin, outside target/.
install:
    cargo install --path . --locked --force
