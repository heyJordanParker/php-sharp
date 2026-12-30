//! The plain PHP the program names, read as it is named.
//!
//! That is the file that declares a class, the files of the classes above it, and the files of functions Composer loads
//! on each request. Nothing is ever reported inside them.

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;
use mago_word::word;

use super::Checker;

/// Where the plain PHP of a project and its packages is.
pub trait Plain {
    /// The file that declares the class `full`.
    fn class(&self, full: &[u8]) -> Option<File>;

    /// The files of functions Composer loads on each request.
    fn functions(&self) -> Vec<File>;

    /// The folders that hold classes of the namespace `namespace`.
    fn holders(&self, namespace: &[u8]) -> Vec<Vec<u8>>;
}

fn scan(file: &File) -> CodebaseMetadata {
    let arena = LocalArena::new();
    let program = parse_file(&arena, file);
    let resolved = NameResolver::new(&arena).resolve(program);

    scan_program(&arena, file, program, &resolved, mago_php_version::PHPVersion::default())
}

impl Checker<'_> {
    /// Takes in the class `full` and each one above it that nothing holds yet.
    pub(super) fn load(&mut self, full: &[u8]) {
        if !self.tried.insert(full.to_ascii_lowercase()) {
            return;
        }
        let mut read = CodebaseMetadata::new();
        let mut next = vec![full.to_vec()];
        while let Some(one) = next.pop() {
            if self.prelude.get_class_like(word(&one)).is_some() || read.get_class_like(word(&one)).is_some() {
                continue;
            }
            let Some(file) = self.plain.class(&one) else {
                continue;
            };
            let found = scan(&file);
            for class in found.class_likes.values() {
                let above = class.direct_parent_class.iter().chain(&class.direct_parent_interfaces);
                next.extend(above.chain(&class.used_traits).map(|name| name.as_bytes().to_vec()));
            }
            read.extend(found);
        }
        self.take_in(read);
    }

    /// Takes in the functions Composer loads on each request, once.
    pub(super) fn load_functions(&mut self) {
        if std::mem::replace(&mut self.functions_loaded, true) {
            return;
        }
        let mut read = CodebaseMetadata::new();
        for file in self.plain.functions() {
            read.extend(scan(&file));
        }
        self.take_in(read);
    }

    fn take_in(&mut self, read: CodebaseMetadata) {
        if read.class_likes.is_empty() && read.function_likes.is_empty() && read.constants.is_empty() {
            return;
        }
        self.prelude.extend(read);
        // What the prelude holds is filled already, so only what was just read is.
        mago_codex::populator::populate_codebase(
            &mut self.prelude,
            &mut SymbolReferences::new(),
            mago_word::WordSet::default(),
            mago_hash::HashSet::default(),
        );
    }
}
