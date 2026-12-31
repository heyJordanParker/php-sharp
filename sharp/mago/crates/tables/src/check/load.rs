//! The plain PHP the program names, read as it is named.
//!
//! That is the file that declares a class, the files of the classes above it, and the files of functions Composer loads
//! on each request. Nothing is ever reported inside them.

use super::Repeat;
use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::decode_part;
use mago_codex::metadata::encode_part;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_database::file::File;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;
use mago_word::Word;
use mago_word::WordSet;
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

    /// The project's own plain PHP files.
    fn project_files(&self) -> Vec<File>;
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
            let path = file.name.as_ref() as &[u8];
            let package = path.starts_with(b"vendor/")
                || path.windows(8).any(|part| part == b"/vendor/")
                || self.tables.own_packages.iter().any(|folder| path.starts_with(folder));
            for class in found.class_likes.values() {
                if !package {
                    self.app_plain.insert(class.original_name.as_bytes().to_ascii_lowercase());
                }
                let above = class.direct_parent_class.iter().chain(&class.direct_parent_interfaces);
                next.extend(above.chain(&class.used_traits).map(|name| name.as_bytes().to_vec()));
            }
            read.extend(found);
        }
        self.take_in(read);
    }

    /// Refuses each class-like of the project's plain PHP that a PHP# one already takes the name of.
    pub(super) fn repeats_outside(&mut self) {
        let files = self.plain.project_files();
        if files.is_empty() {
            return;
        }
        let names = &self.tables.names;
        let held: HashSet<&[u8]> = self.declarations.by_name.keys().map(|&name| names.text(name)).collect();
        for file in files {
            for class in scan(&file).class_likes.values() {
                if held.contains(class.original_name.as_bytes()) {
                    let path = file.name.as_ref().into();
                    self.report.repeats.push(Repeat { path, offset: class.span.start.offset });
                }
            }
        }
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

    /// Fills what was read with what it inherits, and keeps it in the bytes it takes to read it again.
    ///
    /// The fill walks a codebase of its own, which holds what was read and the classes directly above it: a walk of
    /// everything held would decode every built-in.
    #[expect(clippy::expect_used, reason = "what was just encoded decodes")]
    fn take_in(&mut self, mut read: CodebaseMetadata) {
        if read.class_likes.is_empty() && read.function_likes.is_empty() && read.constants.is_empty() {
            return;
        }
        let above: Vec<Word> = read
            .class_likes
            .values()
            .flat_map(|class| {
                let above = class.direct_parent_class.iter().chain(&class.direct_parent_interfaces);

                above.chain(&class.used_traits).copied()
            })
            .collect();
        let mut held_classes = Vec::new();
        let mut held_methods = Vec::new();
        for name in above {
            let name = self.prelude.class_key(name);
            if read.class_likes.contains_key(&name) {
                continue;
            }
            let Some(class) = self.prelude.class_likes.get(&name) else {
                continue;
            };
            for method in class.declaring_method_ids.values() {
                let key = (self.prelude.class_key(method.get_class_name()), method.get_method_name());
                if let Some(found) = self.prelude.function_likes.map().get(&key) {
                    held_methods.push(key);
                    read.function_likes.insert(key, found.clone());
                }
            }
            held_classes.push(name);
            read.class_likes.insert(name, class.clone());
        }
        read.symbols.extend_ref(&self.prelude.symbols);
        mago_codex::populator::populate_codebase(
            &mut read,
            &mut SymbolReferences::new(),
            WordSet::default(),
            HashSet::default(),
        );
        for name in held_classes {
            read.class_likes.remove(&name);
        }
        for key in held_methods {
            read.function_likes.remove(&key);
        }
        let bytes = encode_part(&read).expect("what was read encodes");
        drop(read);
        self.prelude.extend(decode_part(&bytes).expect("what was just encoded decodes"));
    }
}
