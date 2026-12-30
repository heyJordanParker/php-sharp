use mago_word::Word;

use crate::method_code::MethodCode;
use crate::method_code::MethodEntry;
use crate::method_code::SHORTEST_METHOD;

/// Represents a signature node for a definition (function, class, method, constant, etc.).
///
/// This structure forms a hierarchical tree where top-level symbols (classes, functions)
/// can have children (methods, properties within classes).
///
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DefSignatureNode {
    /// The name of the symbol (e.g., "Foo" for class Foo, "bar" for method bar)
    pub name: Word,

    /// Whether this node represents a function or method
    pub is_function: bool,

    /// Nested symbols (e.g., methods and properties within a class)
    pub children: Vec<DefSignatureNode>,

    /// Position-insensitive fingerprint hash covering the entire definition.
    /// Any change to signature, body, modifiers, or attributes will change this hash.
    pub hash: u64,

    /// Signature-only fingerprint hash, excluding function/method bodies.
    /// Used by the differ to determine cascade invalidation: if only the body changed
    /// (signature_hash unchanged), dependents are not invalidated — only the changed
    /// file itself is re-analyzed.
    pub signature_hash: u64,

    /// For a constructor, what a call of it can take from its declaration: the hash of the signature with no parameter,
    /// then each parameter's hash, in order. Empty for every other declaration.
    pub call_hashes: Vec<u64>,

    /// A PHP# method's code as the build compares it, which [`crate::method_code`] reads. A store keeps no signature's
    /// code, since the repeated-code check keeps what it reads in an index of its own.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub code: Option<Box<MethodCode>>,
}

impl DefSignatureNode {
    /// Creates a new `DefSignatureNode` with the given parameters.
    #[inline]
    #[must_use]
    pub fn new(name: Word, is_function: bool, hash: u64, signature_hash: u64) -> Self {
        Self { name, is_function, children: Vec::new(), hash, signature_hash, call_hashes: Vec::new(), code: None }
    }
}

/// Represents the signature of an entire file.
///
/// This contains all top-level definitions (classes, interfaces, traits, enums,
/// functions, constants) in the file as a flat vector. Nested definitions
/// (methods, properties) are stored within the `children` of their parent nodes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FileSignature {
    pub hash: u64,
    pub ast_nodes: Vec<DefSignatureNode>,
    /// Whether the methods hold their code, which the signature of a file a scan read does, and a stored one doesn't.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub coded: bool,
}

impl FileSignature {
    /// Each method of the file that is long enough to repeat another, with its code, as the file writes them.
    #[must_use]
    pub fn method_codes(&self) -> Vec<MethodEntry> {
        let classes = self.ast_nodes.iter();

        classes
            .flat_map(|class| {
                class.children.iter().filter_map(|member| {
                    // A block is longer than the shortest method, so a shorter one holds neither.
                    let code = member.code.as_deref().filter(|code| code.length >= SHORTEST_METHOD)?.clone();

                    Some(MethodEntry { class: class.name, method: member.name, code })
                })
            })
            .collect()
    }
}
