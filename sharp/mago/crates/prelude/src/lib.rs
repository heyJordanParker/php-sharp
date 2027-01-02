//! A crate for building and loading Mago's "prelude".
//!
//! The prelude contains the pre-compiled `Database` and `CodebaseMetadata` for all
//! of PHP's built-in symbols (functions, classes, constants, etc.). This is
//! essential for providing accurate analysis, especially in environments like WASM
//! where stubs cannot be loaded from the filesystem.
//!
//! ## Workflow
//!
//! 1.  **At Compile Time:** the crate's own `build.rs` analyzes every stub file once, encodes the result and writes it
//!     to `prelude.bin` in its `OUT_DIR`, which the crate embeds as [`ENCODED`], and the constants, the
//!     function-likes, and the class-likes with their scans of its codebase each as one part to a file of its own, which
//!     the crate embeds as [`ENCODED_ENTRIES`].
//!
//! 2.  **At Runtime:** every reader calls `Prelude::decode()` on [`ENCODED`] to reconstruct the prelude in memory.
//!
//! The `build` feature gives the crate's bench `Prelude::build()`, the analysis the build script runs.

#[cfg(feature = "serde")]
use bincode::config::standard;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_database::Database;

#[cfg(feature = "serde")]
use crate::error::PreludeError;

#[cfg(feature = "serde")]
pub mod error;

#[cfg(feature = "build")]
pub mod build;

mod prelude;

pub use prelude::Prelude;

/// The prelude the crate's build script encoded, which every reader decodes.
#[allow(clippy::large_include_file)]
pub const ENCODED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/prelude.bin"));

/// The constants, the function-likes, and the class-likes of the codebase [`ENCODED`] holds, each as a codebase part.
///
/// A store's restore decodes them together and lays its stored parts over them. The class-likes' part holds their scans.
#[allow(clippy::large_include_file)]
pub const ENCODED_ENTRIES: [&[u8]; 3] = [
    include_bytes!(concat!(env!("OUT_DIR"), "/prelude-constants.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/prelude-function-likes.bin")),
    include_bytes!(concat!(env!("OUT_DIR"), "/prelude-class-likes.bin")),
];

impl Prelude {
    /// Decodes a prelude from a byte slice.
    ///
    /// This is the primary runtime function, used to load a pre-compiled prelude
    /// that was embedded in the binary. It is a very fast operation.
    ///
    /// # Errors
    ///
    /// Returns a [`PreludeError`] if deserialization fails due to corrupted or
    /// incompatible binary data.
    #[cfg(feature = "serde")]
    pub fn decode(bytes: &[u8]) -> Result<Self, PreludeError> {
        let (prelude, _) = bincode::serde::decode_from_slice(bytes, standard())?;

        Ok(prelude)
    }

    /// Decodes only the prelude's database from a byte slice, without building its codebase.
    ///
    /// bincode decodes fields in order and `database` is the first field of [`Prelude`],
    /// so decoding stops after the database.
    ///
    /// # Errors
    ///
    /// Returns a [`PreludeError`] if deserialization fails due to corrupted or
    /// incompatible binary data.
    #[cfg(feature = "serde")]
    pub fn decode_database(bytes: &[u8]) -> Result<Database<'static>, PreludeError> {
        let (database, _) = bincode::serde::decode_from_slice(bytes, standard())?;

        Ok(database)
    }

    /// (Builder-only) Builds the prelude by parsing and analyzing all embedded PHP stub files.
    ///
    /// This is the analysis the crate's build script runs, which the crate's bench runs with the `build` feature.
    #[cfg(feature = "build")]
    #[must_use]
    pub fn build() -> Self {
        build::build_prelude_internal()
    }
}

impl Default for Prelude {
    fn default() -> Self {
        let configuration =
            mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
                .into_static();

        Self {
            database: mago_database::Database::new(configuration),
            metadata: CodebaseMetadata::default(),
            symbol_references: SymbolReferences::default(),
        }
    }
}
