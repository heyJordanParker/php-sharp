//! The classes the project's own plain PHP names, which are uses of them. The files are read for names alone: nothing
//! in them is checked.

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file;

/// Each class plain PHP names, in lowercase, with the namespaces of the code that names it.
#[derive(Default)]
pub(super) struct PlainUses {
    pub(super) classes: HashMap<Vec<u8>, HashSet<Vec<u8>>>,
}

pub(super) fn read(files: &[File]) -> PlainUses {
    let mut uses = PlainUses::default();
    let mut arena = LocalArena::new();
    for file in files {
        let program = parse_file(&arena, file);
        let names = NameResolver::new(&arena).resolve(program);
        let mut reader = Reader { uses: &mut uses, names: &names, namespace: Vec::new(), imports: HashMap::default() };
        reader.node(Node::Program(program));
        for comment in program.trivia.iter().filter(|trivia| trivia.kind.is_docblock()) {
            reader.docblock(comment.value);
        }
        arena.reset();
    }

    uses
}

struct Reader<'uses, 'arena> {
    uses: &'uses mut PlainUses,
    names: &'uses ResolvedNames<'arena>,
    namespace: Vec<u8>,
    /// What each `use` line makes a short name stand for.
    imports: HashMap<Vec<u8>, Vec<u8>>,
}

impl<'arena> Reader<'_, 'arena> {
    fn node(&mut self, node: Node<'_, 'arena>) {
        match node {
            Node::Namespace(namespace) => {
                self.namespace =
                    namespace.name.as_ref().map_or_else(Vec::new, |name| name.value().to_ascii_lowercase());
                node.visit_children(&mut |child| {
                    if !matches!(child, Node::Identifier(_)) {
                        self.node(child);
                    }
                });
            }
            // An import alone names no class, and neither does a class that is only caught or tested for.
            Node::UseItem(item) => {
                let full = self.names.resolve(&item.name).unwrap_or_else(|| item.name.value());
                let short = match &item.alias {
                    Some(alias) => alias.identifier.value,
                    None => full.rsplit(|&byte| byte == b'\\').next().unwrap_or(full),
                };
                self.imports.insert(short.to_ascii_lowercase(), full.to_ascii_lowercase());
            }
            Node::TryCatchClause(clause) => self.node(Node::Block(&clause.block)),
            Node::Binary(binary) if binary.operator.is_instanceof() => self.node(Node::Expression(binary.lhs)),
            Node::Identifier(identifier) => self.name(identifier),
            _ => node.visit_children(&mut |child| self.node(child)),
        }
    }

    fn name(&mut self, identifier: &Identifier<'arena>) {
        if let Some(full) = self.names.resolve(identifier) {
            self.used(full.to_ascii_lowercase());
        }
    }

    fn used(&mut self, full: Vec<u8>) {
        self.uses.classes.entry(full).or_default().insert(self.namespace.clone());
    }

    /// The classes the tags of a docblock name. `@see` only points at one.
    fn docblock(&mut self, comment: &[u8]) {
        for line in comment.split(|&byte| byte == b'\n') {
            let Some(at) = line.iter().position(|&byte| byte == b'@') else {
                continue;
            };
            let tag = &line[at..];
            if tag.starts_with(b"@see") {
                continue;
            }
            let part = |byte: &u8| !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'\\' | b'@' | b'$' | b'-');
            for written in tag.split(part).filter(|word| word.first().is_some_and(|&byte| !b"@$".contains(&byte))) {
                let written = written.to_ascii_lowercase();
                let full = if let Some(full) = written.strip_prefix(b"\\") {
                    full.to_vec()
                } else {
                    let end = written.iter().position(|&byte| byte == b'\\').unwrap_or(written.len());
                    match self.imports.get(&written[..end]) {
                        Some(imported) => [imported.as_slice(), &written[end..]].concat(),
                        None if self.namespace.is_empty() => written,
                        None => [self.namespace.as_slice(), b"\\", &written].concat(),
                    }
                };
                self.used(full);
            }
        }
    }
}
