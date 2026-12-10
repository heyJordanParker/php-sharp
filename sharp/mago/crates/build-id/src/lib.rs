//! An identifier for the build that produced this binary.
//!
//! [`BUILD_ID`] is a hash of every workspace Rust source, every `Cargo.toml`, `Cargo.lock`, the root
//! `build.rs`, the prelude stubs and the Lean runtime library it embeds, and the rustc version,
//! profile, and target. Two binaries built from the same inputs carry the same ID, and any change
//! to one of them changes it.

/// The identifier of the build that produced this binary.
#[allow(clippy::unreadable_literal)]
pub const BUILD_ID: u128 = include!(concat!(env!("OUT_DIR"), "/build_id.rs"));
