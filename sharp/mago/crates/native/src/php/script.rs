//! The text PHP's `eval` takes and the files it includes: their top-level statements, and what they declare.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Statement;
use mago_syntax::parser::parse_file_content;

use super::BUILT_IN;
use super::Body;
use super::Declared;
use super::Front;
use super::Kind;
use super::THROWABLE;
use super::Unit;
use super::find;
use super::full_name;
use crate::front::Unsupported;
use crate::mir;

/// What a text or a file lowers to. The first function runs the top-level statements.
pub struct Script {
    pub classes: Vec<mir::Class>,
    pub functions: Vec<mir::Function>,
    /// The functions it declares, by name.
    pub declared: Vec<(Vec<u8>, mir::FunctionId)>,
}

/// The classes and functions of `text`, as `eval` takes it: with no opening tag. The first function runs the top-level
/// statements, and gives null where they end with no `return`.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_script(text: &[u8]) -> Result<Script, Unsupported> {
    lower_source("eval", &[b"<?php ", text].concat(), mir::Expression::Null(mir::Type::Mixed))
}

/// The classes and functions of a PHP file, as `include` takes it. The first function runs the top-level statements, and
/// gives 1 where they end with no `return`.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_file(file: &str, source: &[u8]) -> Result<Script, Unsupported> {
    let one = mir::Expression::Boxed(mir::Type::Int, Box::new(mir::Expression::Int(1)));

    lower_source(file, source, one)
}

fn lower_source(name: &str, source: &[u8], end: mir::Expression) -> Result<Script, Unsupported> {
    let arena = LocalArena::new();
    let mut classes = Vec::new();
    let mut names = Vec::new();
    let mut newlines = Vec::new();
    let mut statements: &[Statement<'_>] = &[];
    for (place, (file, source)) in [(name, source), (BUILT_IN, THROWABLE)].into_iter().enumerate() {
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
        file: name,
        strict: 0,
        name: b"",
        full: b"",
        unit: 0,
        members: &[],
        implements: Vec::new(),
        class: None,
        parent: None,
        enumeration: None,
        traits: Vec::new(),
    });

    let mut front = Front {
        file: name,
        class: top,
        text: top,
        classes,
        names,
        newlines,
        used: Vec::new(),
        called: Vec::new(),
        script: true,
        scoped: false,
        functions: statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::Function(function) => Some(function),
                _ => None,
            })
            .collect(),
        first: 1,
        slots: Vec::new(),
        made: HashSet::default(),
        closures: HashMap::default(),
        named: HashSet::default(),
        runs_text: false,
    };
    let mut body = Body { returns: Some((mir::Type::Mixed, None)), ..Body::default() };
    let mut written = Vec::new();
    front.top_level(&mut body, statements, &mut written)?;
    // The statements are written first, since a function they call takes its place after theirs.
    let script = scripted(name.as_bytes(), 0, body, written, end);
    let declared = front.functions.clone().into_iter();
    let declared = declared.map(|held| (held.name.value.to_vec(), front.function_of(top, held.name.value))).collect();
    let (classes, mut functions) = front.program(Vec::new())?;
    functions.insert(0, script);

    Ok(Script { classes, functions, declared })
}

impl Front<'_> {
    /// Writes the statements at a file's top, those in its namespaces among them.
    fn top_level(
        &mut self,
        body: &mut Body,
        statements: &[Statement<'_>],
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for statement in statements {
            match statement {
                Statement::Class(_) | Statement::Interface(_) | Statement::Function(_) => {}
                Statement::Enum(_) | Statement::Trait(_) => {}
                Statement::Use(_) | Statement::Declare(_) => {}
                Statement::Namespace(namespace) => {
                    self.top_level(body, namespace.statements().as_slice(), written)?;
                }
                _ => self.statement(body, statement, written)?,
            }
        }

        Ok(())
    }

    /// A call of a function the script declares, or none where it declares no function of the name.
    pub(super) fn script_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Option<(mir::Expression, mir::Type)>, Unsupported> {
        let Some(function) = self.functions.iter().copied().find(|one| one.name.value.eq_ignore_ascii_case(name))
        else {
            return Ok(None);
        };
        let parameters = &function.parameter_list.parameters;
        if arguments.len() > parameters.len() {
            return self.refuse(expression, "A call with more arguments than parameters");
        }
        let mut passed = Vec::with_capacity(parameters.len());
        for (place, parameter) in parameters.iter().enumerate() {
            let argument = match (arguments.get(place), parameter.default_value.as_ref()) {
                (Some(argument), _) => *argument,
                (None, Some(default)) => default.value,
                (None, None) => return self.refuse(expression, "A call with fewer arguments than parameters"),
            };
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }
        let Some(top) = self.classes.iter().position(|declared| declared.name.is_empty()) else {
            return self.refuse(expression, "A call outside a script");
        };
        let id = self.function_of(top, function.name.value);

        Ok(Some((mir::Expression::Call(id, passed), mir::Type::Mixed)))
    }

    /// A script's call of a static method on a class it does not declare.
    pub(super) fn foreign_static(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<Option<(mir::Expression, Option<Kind>)>, Unsupported> {
        let Expression::Call(Call::StaticMethod(call)) = expression else {
            return Ok(None);
        };
        let (Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) = (call.class, &call.method)
        else {
            return Ok(None);
        };
        if !self.script || self.class_at(class).is_some() {
            return Ok(None);
        }
        let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit)) else {
            return Ok(None);
        };
        let class = full_name(unit, class);
        let arguments: Vec<_> = call.argument_list.arguments.iter().map(|argument| argument.value()).collect();
        let (called, kind) = self.named_call(body, "sharp_call_static", &[class, method.value], &arguments)?;

        Ok(Some((called, Some((kind, None)))))
    }

    /// A call of what the script does not declare, which the program finds by its name while it runs.
    pub(super) fn named_call(
        &mut self,
        body: &mut Body,
        symbol: &'static str,
        names: &[&[u8]],
        arguments: &[&Expression<'_>],
    ) -> Result<(mir::Expression, mir::Type), Unsupported> {
        let mut passed: Vec<_> = names.iter().map(|name| mir::Expression::Text(name.to_vec())).collect();
        for argument in arguments {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        Ok((mir::Expression::Runtime(symbol, mir::Type::Mixed, passed), mir::Type::Mixed))
    }

    /// A function the script declares, whose parameters and result hold values of any type, each checked against the
    /// type it declares.
    pub(super) fn script_function(&mut self, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let Some(function) = self.functions.iter().copied().find(|one| one.name.value.eq_ignore_ascii_case(name))
        else {
            return Err(self.unsupported("A call of a function the script does not declare"));
        };
        let mut body = Body { returns: Some((mir::Type::Mixed, None)), ..Body::default() };
        let mut statements = Vec::new();
        for parameter in function.parameter_list.parameters.iter() {
            if parameter.ampersand.is_some() || parameter.ellipsis.is_some() {
                return self.refuse(parameter, "A parameter by reference or variadic");
            }
            let local = self.store(&mut body, parameter, parameter.variable.name, (mir::Type::Mixed, None))?;
            if let Some(mask) = self.check_of(parameter.hint.as_ref()) {
                let checked = mir::Expression::Checked(mask, Box::new(mir::Expression::Local(local)));
                statements.push(mir::Statement::Set(local, checked));
            }
        }
        let parameters = body.locals.len();
        body.checked = self.check_of(function.return_type_hint.as_ref().map(|hint| &hint.hint));
        for statement in function.body.statements.iter() {
            self.statement(&mut body, statement, &mut statements)?;
        }
        Ok(scripted(name, parameters, body, statements, mir::Expression::Null(mir::Type::Mixed)))
    }
}

/// A function of a script, whose variables are null until they are written, and which gives `end` where it ends with no
/// `return`.
fn scripted(
    name: &[u8],
    parameters: usize,
    body: Body,
    written: Vec<mir::Statement>,
    end: mir::Expression,
) -> mir::Function {
    let unset = body.locals.iter().enumerate().skip(parameters).filter(|(_, kind)| **kind == mir::Type::Mixed);
    let null = || mir::Expression::Null(mir::Type::Mixed);
    let mut statements: Vec<_> = unset.map(|(at, _)| mir::Statement::Set(mir::Local(at), null())).collect();
    statements.extend(written);
    if !matches!(statements.last(), Some(mir::Statement::Return(_))) {
        statements.push(mir::Statement::Return(Some(end)));
    }

    mir::Function {
        asynchronous: false,
        name: name.to_vec(),
        parameters,
        locals: body.locals,
        returns: Some(mir::Type::Mixed),
        body: statements,
    }
}
