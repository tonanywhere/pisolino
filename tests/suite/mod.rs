//! Unit tests for this crate, compiled into the lib's test harness through
//! `crate::integration` (see `src/lib.rs`). Each file is one source module;
//! declare a new one below.

mod adapter_claude;
mod adapter_codex;
mod adapter_codex_protocol;
mod adapter_codex_runtime;
mod adapter_omp;
mod config;
mod interrupt;
mod supervisor;
mod transport;
mod transport_stream;
