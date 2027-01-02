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
//!     to `prelude.bin` in its `OUT_DIR`, which the crate embeds as [`ENCODED`], the class-likes, scans and
//!     function-likes of its codebase as one part to `prelude-entries.bin`, which [`Prelude::entries`] decodes, and the
//!     words of both to `prelude-words.bin`, which [`start_interner`] gives the interner.
//!
//! 2.  **At Runtime:** every reader calls `Prelude::decode()` on [`ENCODED`] to reconstruct the prelude in memory.
//!
//! The `build` feature gives the crate's bench `Prelude::build()`, the analysis the build script runs.

#[cfg(feature = "serde")]
use bincode::config::standard;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_database::Database;
use mago_word::image::ImageBytes;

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

/// The class-likes, their scans and the function-likes of the codebase [`ENCODED`] holds, as a codebase part without its
/// table of words, which is the first of [`WORDS`].
#[cfg(feature = "serde")]
#[allow(clippy::large_include_file)]
const ENCODED_ENTRIES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/prelude-entries.bin"));

/// The image of the words of [`ENCODED`], those of [`ENCODED_ENTRIES`] first.
#[allow(clippy::large_include_file)]
const ENCODED_WORDS: &[u8; include_bytes!(concat!(env!("OUT_DIR"), "/prelude-words.bin")).len()] =
    include_bytes!(concat!(env!("OUT_DIR"), "/prelude-words.bin"));

static WORDS: ImageBytes<{ ENCODED_WORDS.len() }> = ImageBytes::new(*ENCODED_WORDS);

/// Has the interner start with the prelude's words, which a program calls before it interns any. Without it the
/// prelude's words are interned one by one.
pub fn start_interner() {
    WORDS.image().install();
}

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

    /// The class-likes, their scans and the function-likes of the codebase [`ENCODED`] holds, as a codebase part, which a
    /// store's restore lays its stored parts over.
    ///
    /// # Errors
    ///
    /// Returns a [`PreludeError`] when the part does not decode, which the one its build encoded does.
    #[cfg(feature = "serde")]
    #[allow(clippy::expect_used, reason = "the build script gives a count")]
    pub fn entries() -> Result<Box<CodebaseMetadata>, PreludeError> {
        let count = env!("PRELUDE_ENTRY_WORDS").parse().expect("the build script counts the entries' words");

        Ok(mago_codex::metadata::decode_embedded_part(WORDS.image().words(count), ENCODED_ENTRIES)?)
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
