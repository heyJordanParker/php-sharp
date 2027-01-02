//! A project as rows of numbers. One pass over each file's nodes fills the rows, and every name is held once.

pub mod check;
pub mod declarations;
pub mod project;
pub mod types;

use std::sync::LazyLock;

use mago_hash::HashMap;
use strum::IntoEnumIterator;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::markup::is_sharp_name;
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Program;
use mago_syntax::cst::Variable;
use mago_syntax::parser::parse_file;

/// The number of a name in [`Names`]. 0 is no name.
pub type Name = u32;

/// Every name of the project, each held once.
#[derive(Default)]
pub struct Names {
    numbers: HashMap<Box<[u8]>, Name>,
    texts: Vec<Box<[u8]>>,
}

impl Names {
    pub fn intern(&mut self, text: &[u8]) -> Name {
        if let Some(&name) = self.numbers.get(text) {
            return name;
        }

        let name = self.numbers.len() as Name + 1;
        self.numbers.insert(text.into(), name);
        self.texts.push(text.into());

        name
    }

    /// The text of `name`, empty for no name.
    #[must_use]
    pub fn text(&self, name: Name) -> &[u8] {
        match name {
            0 => b"",
            _ => &self.texts[name as usize - 1],
        }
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

/// Each kind of node, at its number.
static KINDS: LazyLock<Vec<NodeKind>> = LazyLock::new(|| NodeKind::iter().collect());

/// The rows of one file as bytes hold them: its names in the order it first says them, numbered from 1, and each
/// row, offset and declaration, which name them by those numbers.
#[derive(bincode::Encode, bincode::Decode)]
struct Unit {
    names: Vec<Box<[u8]>>,
    rows: Vec<(u16, Name, u32)>,
    offsets: Vec<(u32, u32)>,
    declarations: Vec<(u16, Name, u32)>,
}

/// The rows of one file as [`Tables::encode`] gives them.
pub struct Encoded {
    /// Every row.
    pub whole: Vec<u8>,
    /// The rows but those inside method bodies, which are all another file's check reads of it. They stay the same while
    /// only its bodies and its text's places change.
    pub declared: Vec<u8>,
}

impl Unit {
    /// The unit without the rows inside method bodies, and without offsets, its names numbered again.
    fn declared(&self) -> Self {
        let mut declared = Self { names: Vec::new(), rows: Vec::new(), offsets: Vec::new(), declarations: Vec::new() };
        let mut names = vec![0; self.names.len() + 1];
        let mut name = |old: Name, kept: &mut Vec<Box<[u8]>>| {
            let Some(new) = names.get_mut(old as usize) else {
                return 0;
            };
            if *new == 0 && old != 0 {
                kept.extend(self.names.get(old as usize - 1).cloned());
                *new = kept.len() as Name;
            }

            *new
        };
        // The number each row takes, or that of the first kept row after it.
        let mut numbers = Vec::with_capacity(self.rows.len() + 1);
        let mut inside = 0;
        // The row of the block or expression a method's body is.
        let mut body = usize::MAX;
        for (row, &(kind, old, end)) in self.rows.iter().enumerate() {
            numbers.push(declared.rows.len() as u32);
            if row < inside {
                continue;
            }
            if kind == NodeKind::MethodBody as u16 {
                body = row + 1;
            } else if row == body {
                inside = end as usize;
            }
            let new = name(old, &mut declared.names);
            declared.rows.push((kind, new, end));
        }
        numbers.push(declared.rows.len() as u32);
        for row in &mut declared.rows {
            row.2 = numbers.get(row.2 as usize).copied().unwrap_or_default();
        }
        for &(kind, old, row) in &self.declarations {
            let number = numbers.get(row as usize).copied().unwrap_or_default();
            if numbers.get(row as usize + 1) != Some(&number) {
                let new = name(old, &mut declared.names);
                declared.declarations.push((kind, new, number));
            }
        }

        declared
    }
}

/// One node of a file, in pre-order: its children are the rows of its file from the next one up to `end`.
///
/// A project holds millions of rows, so a row takes no padding: a field is read by value.
#[derive(Clone, Copy)]
#[repr(Rust, packed(2))]
pub struct Row {
    pub kind: NodeKind,
    /// The resolved name of an identifier, the text of a variable or a member's name, or 0.
    pub name: Name,
    /// The number, in its file, of the first row after this node's subtree.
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

/// Where a file is in its project, by its path there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// `app/Web.sharp`.
    WebEntry,
    /// A file of `app/Migrations/`.
    Migrations,
    /// A file of `tests/`.
    Tests,
    /// Any other file of `app/`.
    Project,
    /// A file of a package, or one the compile refuses before it checks any.
    Outside,
}

impl Place {
    fn of(path: &[u8]) -> Self {
        if path == b"app/Web.sharp" {
            Self::WebEntry
        } else if path.starts_with(b"app/Migrations/") {
            Self::Migrations
        } else if path.starts_with(b"tests/") {
            Self::Tests
        } else if path.starts_with(b"app/") {
            Self::Project
        } else {
            Self::Outside
        }
    }
}

/// The rows of every file read so far.
#[derive(Default)]
pub struct Tables {
    pub names: Names,
    /// The rows of each file, held at exactly their size.
    pub files: Vec<Box<[Row]>>,
    /// Where each file is in its project.
    pub places: Vec<Place>,
    /// The environment each file holds a module for by its name: empty for `Module.sharp`, and none for a file no
    /// module is named.
    pub module_files: Vec<Option<Box<[u8]>>>,
    /// The path of each file in its project.
    pub paths: Vec<Box<[u8]>>,
    /// The files of the project's extension hosts, by their paths.
    pub hosts: Vec<Box<[u8]>>,
    /// The folder of each package of the project's own that sits in its folder, ending in `/`.
    pub own_packages: Vec<Box<[u8]>>,
    /// Whether the project is a library, whose uses are in the projects that install it.
    pub library: bool,
    pub declarations: Vec<Declaration>,
    /// Where each row of the file read last starts and ends in it. A project's rows hold neither, so what reports a
    /// line, or reads an answer at a node, reads that file again.
    pub offsets: Vec<(u32, u32)>,
    /// The rows of the file being read, kept for the next file to fill again.
    reading: Vec<Row>,
}

impl Tables {
    /// The offset of the row `row` in the file `name` holding `contents`, read again. The name's extension says which
    /// language the file is in.
    pub fn offset(arena: &LocalArena, name: &[u8], contents: &[u8], row: u32) -> (usize, usize) {
        let mut one = Self::default();
        one.read(arena, &File::ephemeral(name.to_vec().into(), contents.to_vec().into()));

        let (start, end) = one.offsets[row as usize];

        (start as usize, end as usize)
    }

    /// Where each row of the file read last stands, as what a test reads is kept by it. A list pattern's test stands
    /// on its `[` alone.
    #[must_use]
    pub fn spans(&self) -> Vec<(u32, u32)> {
        let kinds = self.files.last().into_iter().flatten().map(|row| row.kind);

        kinds
            .zip(&self.offsets)
            .map(|(kind, &(start, end))| (start, if kind == NodeKind::ListPattern { start + 1 } else { end }))
            .collect()
    }

    /// The row of each node of the file `name` holding `contents`, by its kind and where it starts and ends, which
    /// is how compiling and law proving find a node's answers.
    pub fn rows_by_node(arena: &LocalArena, name: &[u8], contents: &[u8]) -> HashMap<(NodeKind, u32, u32), u32> {
        let mut one = Self::default();
        one.read(arena, &File::ephemeral(name.to_vec().into(), contents.to_vec().into()));

        let rows = one.files.first().into_iter().flatten().zip(&one.offsets).enumerate();

        rows.map(|(row, (node, &(start, end)))| ((node.kind, start, end), row as u32)).collect()
    }

    /// Reads `file` into rows. The parsed tree lives in `arena` until the caller resets it.
    pub fn read(&mut self, arena: &LocalArena, file: &File) {
        let program = parse_file(arena, file);
        let resolved = NameResolver::new(arena).resolve(program);
        self.offsets.clear();
        let mut reader = Reader { tables: self, names: &resolved, program };
        reader.node(Node::Program(program));
        self.files.push(self.reading.as_slice().into());
        self.place(&file.name);
        self.reading.clear();
    }

    /// The rows of `file` alone, as the bytes [`Tables::append`] reads.
    ///
    /// # Errors
    ///
    /// Returns the error of encoding them.
    pub fn encode(arena: &LocalArena, file: &File) -> Result<Encoded, bincode::error::EncodeError> {
        let mut one = Self::default();
        one.read(arena, file);
        let rows = one.files.first().into_iter().flatten();
        let unit = Unit {
            rows: rows.map(|&Row { kind, name, end }| (kind as u16, name, end)).collect(),
            names: one.names.texts,
            offsets: one.offsets,
            declarations: one
                .declarations
                .iter()
                .map(|declaration| (declaration.kind as u16, declaration.name, declaration.row))
                .collect(),
        };
        // A save decodes every file's rows, which numbers of one width cost fewer instructions to read.
        let config = bincode::config::standard().with_fixed_int_encoding();

        Ok(Encoded {
            whole: bincode::encode_to_vec(&unit, config)?,
            declared: bincode::encode_to_vec(unit.declared(), config)?,
        })
    }

    /// Reads into rows what [`Tables::encode`] gave of the file `name`, as [`Tables::read`] reads the file. False, with
    /// no file read, when `bytes` aren't such rows.
    pub fn append(&mut self, name: &[u8], bytes: &[u8]) -> bool {
        let Ok((unit, _)) =
            bincode::decode_from_slice::<Unit, _>(bytes, bincode::config::standard().with_fixed_int_encoding())
        else {
            return false;
        };
        let names: Vec<Name> =
            std::iter::once(0).chain(unit.names.iter().map(|text| self.names.intern(text))).collect();
        let lookup = |local: Name| names.get(local as usize).copied();
        let row = |&(kind, name, end): &(u16, Name, u32)| {
            Some(Row { kind: *KINDS.get(usize::from(kind))?, name: lookup(name)?, end })
        };
        let file = self.files.len() as u32;
        let declaration = |&(kind, name, row): &(u16, Name, u32)| {
            Some(Declaration { kind: *KINDS.get(usize::from(kind))?, name: lookup(name)?, file, row })
        };
        let (Some(rows), Some(declarations)) = (
            unit.rows.iter().map(row).collect::<Option<Box<[Row]>>>(),
            unit.declarations.iter().map(declaration).collect::<Option<Vec<_>>>(),
        ) else {
            return false;
        };
        self.declarations.extend(declarations);
        self.offsets = unit.offsets;
        self.files.push(rows);
        self.place(name);

        true
    }

    /// What the name of the file just read says of it.
    /// Whether the file `file` is one of these and written in plain PHP, which has none of PHP#'s own rules.
    #[must_use]
    pub fn plain(&self, file: u32) -> bool {
        self.paths.get(file as usize).is_some_and(|path| !is_sharp_name(path))
    }

    fn place(&mut self, name: &[u8]) {
        self.places.push(Place::of(name));
        self.paths.push(name.into());
        self.module_files.push(module_file(name));
    }
}

fn module_file(name: &[u8]) -> Option<Box<[u8]>> {
    let name = name.rsplit(|&byte| byte == b'/').next()?;
    if name == b"Module.sharp" {
        return Some(Box::default());
    }
    let environment = name.strip_prefix(b"Module.")?.strip_suffix(b".sharp")?;

    (!environment.is_empty() && !environment.contains(&b'.')).then(|| environment.into())
}

struct Reader<'tables, 'arena> {
    tables: &'tables mut Tables,
    names: &'tables ResolvedNames<'arena>,
    program: &'tables Program<'arena>,
}

impl<'arena> Reader<'_, 'arena> {
    fn node(&mut self, node: Node<'_, 'arena>) {
        let kind = node.kind();

        // `super` and `Self` as values are keywords alone, so they are the keywords with a row.
        if let Node::Expression(Expression::Parent(keyword) | Expression::Self_(keyword)) = node {
            let row = self.tables.reading.len();
            let name = self.source(keyword);
            self.tables.reading.push(Row { kind: NodeKind::Keyword, name, end: row as u32 + 1 });
            self.tables.offsets.push((keyword.span.start.offset, keyword.span.end.offset));

            return;
        }

        // A plain class writes its receiver as a variable, whose rows say `this`, as PHP#'s do.
        if let Node::Variable(Variable::Direct(variable)) = node
            && variable.name == b"$this"
        {
            let name = self.tables.names.intern(b"this");
            let row = self.tables.reading.len() as u32;
            let span = node.span();
            for kind in [NodeKind::ConstantAccess, NodeKind::Identifier] {
                self.tables.reading.push(Row {
                    kind,
                    name: if kind == NodeKind::Identifier { name } else { 0 },
                    end: row + 2,
                });
                self.tables.offsets.push((span.start.offset, span.end.offset));
            }

            return;
        }

        match kind {
            // A keyword and a statement's end say nothing that the kind of their parent doesn't.
            NodeKind::Keyword | NodeKind::Terminator => return,
            // These only say which kind of node their one child is, which the child's row says too.
            NodeKind::Expression
            | NodeKind::Statement
            | NodeKind::Access
            | NodeKind::Argument
            | NodeKind::Call
            | NodeKind::ClassLikeMember
            | NodeKind::ClassLikeMemberSelector => {
                node.visit_children(&mut |child| self.node(child));

                return;
            }
            // `true`, `false` and `null` are keywords, which have no row, so their literal stays and says which.
            NodeKind::Literal
                if !matches!(node, Node::Literal(Literal::True(_) | Literal::False(_) | Literal::Null(_))) =>
            {
                node.visit_children(&mut |child| self.node(child));

                return;
            }
            _ => {}
        }

        let span = node.span();
        let name = match node {
            // The keyword itself has no row.
            Node::ArrowFunction(lambda) if lambda.r#async.is_some() => self.tables.names.intern(b"async"),
            Node::Closure(lambda) if lambda.r#async.is_some() => self.tables.names.intern(b"async"),
            Node::Identifier(identifier) => match self.names.resolve(identifier) {
                Some(resolved) => self.tables.names.intern(resolved),
                None => self.source(identifier),
            },
            Node::LocalIdentifier(identifier) => self.source(identifier),
            Node::DirectVariable(variable) => self.source(variable),
            // Whether an emit is awaited, which its keyword alone says.
            Node::Emit(emit) if emit.r#await.is_some() => self.tables.names.intern(b"await"),
            // Which way a type parameter goes, which its keyword alone says.
            Node::TypeParameter(parameter) if parameter.variance.is_some() => {
                parameter.variance.as_ref().map_or(0, |keyword| self.source(keyword))
            }
            // What these say is in their text alone, since their keyword rows are left out.
            // Whether an argument or a parameter is spread.
            Node::PositionalArgument(argument) if argument.ellipsis.is_some() => self.tables.names.intern(b"..."),
            Node::FunctionLikeParameter(parameter) if parameter.ellipsis.is_some() => self.tables.names.intern(b"..."),
            Node::Modifier(modifier) => self.source(modifier),
            // Whether a method keeps `this` readonly, which its keyword alone says.
            Node::Method(method) if method.readonly.is_some() => self.tables.names.intern(b"readonly"),
            // Whether an interface closes the set of its implementers, which its keyword alone says.
            Node::Interface(interface) if interface.sealed.is_some() => self.tables.names.intern(b"sealed"),
            // Whether a local is disposed at its block's end, which its keyword alone says.
            Node::LocalDeclaration(declaration) if declaration.keyword.is_some() => {
                declaration.keyword.as_ref().map_or(0, |keyword| self.source(keyword))
            }
            Node::Literal(literal) => self.source(literal),
            // How long a binding's service lives, which its keyword alone says.
            Node::Binding(binding) => self.source(&binding.lifetime),
            // What an `extern` line names, as written: the name's own row holds only its class.
            // `extern event` marks the class an event, which its keyword alone says.
            Node::Extern(declaration) if declaration.event.is_some() => {
                let target = [b"event ".as_slice(), declaration.target.value()].concat();

                self.tables.names.intern(&target)
            }
            Node::Extern(declaration) => self.source(&declaration.target),
            // Whether a constructor calls `super` or `this`, which its keyword alone says.
            Node::ConstructorInitializer(initializer) => self.source(&initializer.keyword),
            Node::LiteralInteger(integer) => self.source(integer),
            Node::LiteralString(string) => self.source(string),
            Node::BinaryOperator(operator) => self.source(operator),
            Node::UnaryPrefixOperator(operator) => self.source(operator),
            Node::UnaryPostfixOperator(operator) => self.source(operator),
            Node::AssignmentOperator(operator) => self.source(operator),
            _ => 0,
        };

        let row = self.tables.reading.len();
        self.tables.reading.push(Row { kind, name, end: 0 });
        self.tables.offsets.push((span.start.offset, span.end.offset));
        // A machine is an enum but for its keyword, which alone says so.
        if let Node::Enum(declaration) = node
            && declaration.is_machine()
        {
            let at = self.tables.reading.len();
            let name = self.source(&declaration.r#enum);
            self.tables.reading.push(Row { kind: NodeKind::Keyword, name, end: at as u32 + 1 });
            self.tables.offsets.push((declaration.r#enum.span.start.offset, declaration.r#enum.span.end.offset));
        }
        // A name's row holds its whole text, so the parts it is written in add nothing.
        if kind != NodeKind::Identifier {
            node.visit_children(&mut |child| self.node(child));
        }
        self.tables.reading[row].end = self.tables.reading.len() as u32;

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
            self.tables.declarations.push(Declaration {
                kind,
                name,
                file: self.tables.files.len() as u32,
                row: row as u32,
            });
        }
    }

    /// The number of what `node` says: the text the parser owes it, when the source says it nowhere, or its source.
    fn source(&mut self, node: &impl HasSpan) -> Name {
        let span = node.span();
        let text = match self.program.owed_text(span) {
            Some(owed) => owed,
            None => &self.program.source_text[span.start.offset as usize..span.end.offset as usize],
        };

        self.tables.names.intern(text)
    }

    fn first_name(&self, row: usize) -> Name {
        let end = self.tables.reading[row].end as usize;

        self.tables.reading[row + 1..end]
            .iter()
            .find(|child| {
                matches!(child.kind, NodeKind::Identifier | NodeKind::LocalIdentifier | NodeKind::DirectVariable)
            })
            .map_or(0, |child| child.name)
    }
}
