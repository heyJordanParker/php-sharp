use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_database::Database;

/// A container for the pre-compiled database and metadata of PHP's built-in symbols.
///
/// This struct holds all the necessary, fully-analyzed data for PHP's core library,
/// allowing for instant startup without needing to parse and analyze stubs at runtime.
///
/// The crate's build script includes this file, so the encoding it writes and the library's decoding read one
/// definition, with one field order.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Prelude {
    /// The database of all built-in PHP files.
    pub database: Database<'static>,
    /// The fully populated and analyzed metadata for all symbols in the database.
    pub metadata: CodebaseMetadata,
    /// The collected symbol references from the analysis.
    pub symbol_references: SymbolReferences,
}
