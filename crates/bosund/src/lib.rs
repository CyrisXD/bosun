//! The Bosun daemon library. `main.rs` is a thin wrapper so tests can run a daemon in-process.

/// The daemon version, from Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
