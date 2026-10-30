//! Unit tests for this crate, mirroring `src/` (same relative paths). Every
//! file here is a module of the lib's test harness through `crate::integration`
//! (see `src/lib.rs`), so they cost no extra binary; declare a new module below.

mod adapter;
mod config;
mod interrupt;
mod supervisor;
mod transport;
