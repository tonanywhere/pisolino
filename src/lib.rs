pub mod adapter;
pub mod config;
mod debug;
mod interrupt;
pub mod lifecycle;
pub mod supervisor;
pub mod terminal;
pub mod transport;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Unit tests live in `tests/suite/` and compile into this crate's test
// harness, so they cost no extra test binary.
#[cfg(test)]
#[path = "../tests/suite/mod.rs"]
mod integration;
