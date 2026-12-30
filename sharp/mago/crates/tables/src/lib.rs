//! A project as rows of numbers. One pass over each file's nodes fills the rows, and every name is held once.

use std::collections::HashMap;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::parser::parse_file;

/// The number of a name in [`Names`]. 0 is no name.
pub type Name = u32;

/// Every name of the project, each held once.
#[derive(Default)]
pub struct Names {
    numbers: HashMap<Box<[u8]>, Name>,
}

impl Names {
    pub fn intern(&mut self, text: &[u8]) -> Name {
        if let Some(&name) = self.numbers.get(text) {
            return name;
        }

        let name = self.numbers.len() as Name + 1;
        self.numbers.insert(text.into(), name);

        name
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.numbers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.numbers.is_empty()
    }
}

/// One node of a file, in pre-order: its children are the rows from the next one up to `end`.
#[derive(Clone, Copy)]
pub struct Row {
    pub kind: NodeKind,
    /// The resolved name of an identifier, the text of a variable or a member's name, or 0.
    pub name: Name,
    /// The offset of the node in its file.
    pub at: u32,
    /// The number of the first row after this node's subtree.
    pub end: u32,
}

/// One declaration: a class-like, a function or a member, with the row its subtree starts at.
#[derive(Clone, Copy)]
pub struct Declaration {
    pub kind: NodeKind,
    pub name: Name,
    pub file: u32,
    pub row: u32,
}

/// The rows of every file read so far.
#[derive(Default)]
pub struct Tables {
    pub names: Names,
    pub rows: Vec<Row>,
    pub declarations: Vec<Declaration>,
    pub files: u32,
}

impl Tables {
    /// Reads `file` into rows. The parsed tree lives in `arena` until the caller resets it.
    pub fn read(&mut self, arena: &LocalArena, file: &File) {
        let program = parse_file(arena, file);
        let resolved = NameResolver::new(arena).resolve(program);
        let mut reader = Reader { tables: self, names: &resolved, text: file.contents() };
        reader.node(Node::Program(program));
        self.files += 1;
    }
}

struct Reader<'tables, 'arena> {
    tables: &'tables mut Tables,
    names: &'tables ResolvedNames<'arena>,
    text: &'tables [u8],
}

impl<'arena> Reader<'_, 'arena> {
    fn node(&mut self, node: Node<'_, 'arena>) {
        let kind = node.kind();

        // These only say which kind of node their one child is, which the child's row says too.
        if matches!(kind, NodeKind::Expression | NodeKind::Statement) {
            node.visit_children(&mut |child| self.node(child));

            return;
        }

        let span = node.span();
        let name = match node {
            Node::Identifier(identifier) if identifier.span().start.offset as usize >= self.text.len() => 0,
            Node::Identifier(identifier) => match self.names.resolve(identifier) {
                Some(resolved) => self.tables.names.intern(resolved),
                None => self.source(identifier),
            },
            Node::LocalIdentifier(identifier) => self.source(identifier),
            Node::DirectVariable(variable) => self.source(variable),
            _ => 0,
        };

        let row = self.tables.rows.len();
        self.tables.rows.push(Row { kind, name, at: span.start.offset, end: 0 });
        node.visit_children(&mut |child| self.node(child));
        self.tables.rows[row].end = self.tables.rows.len() as u32;

        if matches!(
            kind,
            NodeKind::Class
                | NodeKind::Interface
                | NodeKind::Trait
                | NodeKind::Enum
                | NodeKind::Function
                | NodeKind::Method
                | NodeKind::Property
                | NodeKind::ClassLikeConstant
        ) {
            // A declaration's own name is the first name among its direct rows.
            let name = self.first_name(row);
            self.tables.declarations.push(Declaration { kind, name, file: self.tables.files, row: row as u32 });
        }
    }

    fn source(&mut self, node: &impl HasSpan) -> Name {
        let span = node.span();
        let text = self.text.get(span.start.offset as usize..span.end.offset as usize);
        if text.is_none() {
            let start = span.start.offset;
            panic!("a name at {start}..{} of a file of {} bytes", span.end.offset, self.text.len());
        }

        self.tables.names.intern(text.unwrap_or_default())
    }

    fn first_name(&self, row: usize) -> Name {
        let end = self.tables.rows[row].end as usize;

        self.tables.rows[row + 1..end]
            .iter()
            .find(|child| matches!(child.kind, NodeKind::LocalIdentifier | NodeKind::DirectVariable))
            .map_or(0, |child| child.name)
    }
}
