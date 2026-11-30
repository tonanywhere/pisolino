#![deny(unsafe_code)]

pub mod adapter;
pub mod config;
mod debug;
mod eintr;
mod idle_screen;
pub mod lifecycle;
pub mod shellsaver;
pub mod supervisor;
pub mod terminal;
pub mod transport;
mod wake_key;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
