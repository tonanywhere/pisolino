//! Every file here except `main/` is a module of the lib harness; `main/` is
//! mounted from `src/main.rs` (bin crate). Paths mirror `src/`, so they cost no
//! extra test binary; declare a new module below.

mod adapter;
mod config;
mod interrupt;
mod supervisor;
mod transport;
