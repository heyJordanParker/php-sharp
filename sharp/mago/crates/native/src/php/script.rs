//! The text PHP's `eval` takes: its top-level statements, and the classes it declares.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_syntax::cst::Statement;
use mago_syntax::parser::parse_file_content;

use super::BUILT_IN;
use super::Body;
use super::Declared;
use super::Front;
use super::THROWABLE;
use super::Unit;
use super::find;
use crate::front::Unsupported;
use crate::mir;

const FILE: &str = "eval";

/// The classes and functions of `text`, as `eval` takes it: with no opening tag. The first function runs the top-level
/// statements.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_script(text: &[u8]) -> Result<(Vec<mir::Class>, Vec<mir::Function>), Unsupported> {
    let source = [b"<?php ", text].concat();
    let arena = LocalArena::new();
    let mut classes = Vec::new();
    let mut names = Vec::new();
    let mut newlines = Vec::new();
    let mut statements: &[Statement<'_>] = &[];
    for (place, (file, source)) in [(FILE, source.as_slice()), (BUILT_IN, THROWABLE)].into_iter().enumerate() {
        let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
        if program.has_errors() {
            return Err(Unsupported { file: file.to_owned(), offset: 0, construct: "A file that does not parse" });
        }
        let resolved = NameResolver::new(&arena).resolve(program);
        let unit = Unit { place, file, strict: 0, names: &resolved };
        find(program.statements.as_slice(), &unit, &mut classes);
        names.push(resolved);
        let ends = source.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
        newlines.push(ends.map(|(at, _)| at).collect::<Vec<_>>());
        if place == 0 {
            statements = program.statements.as_slice();
        }
    }
    // The class the top-level statements are written in, which no name finds.
    let top = classes.len();
    classes.push(Declared {
        file: FILE,
        strict: 0,
        name: b"",
        full: b"",
        unit: 0,
        members: &[],
        implements: Vec::new(),
        class: None,
        parent: None,
        enumeration: None,
    });

    let mut front = Front {
        file: FILE,
        class: top,
        classes,
        names,
        newlines,
        used: Vec::new(),
        called: Vec::new(),
        script: true,
        first: 1,
        slots: Vec::new(),
        made: HashSet::default(),
    };
    let mut body = Body::default();
    let mut written = Vec::new();
    for statement in statements {
        match statement {
            Statement::OpeningTag(_) | Statement::Class(_) | Statement::Interface(_) => {}
            _ => front.statement(&mut body, statement, &mut written)?,
        }
    }
    // The statements are written first, since a function they call takes its place after theirs.
    let script = mir::Function {
        asynchronous: false,
        name: FILE.as_bytes().to_vec(),
        parameters: 0,
        locals: body.locals,
        returns: None,
        body: written,
    };
    let (classes, mut functions) = front.program(Vec::new())?;
    functions.insert(0, script);

    Ok((classes, functions))
}
