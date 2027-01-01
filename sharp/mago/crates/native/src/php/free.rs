//! The functions a package's files declare outside a class. Each is compiled where a call reaches it, and every one of
//! them where the program calls a value or runs a text, so a string finds it in the table of names.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Function;
use mago_syntax::cst::FunctionCall;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::Declared;
use super::Enclosing;
use super::Front;
use super::Kind;
use super::Unit;
use super::after;
use super::builtin;
use super::full_name;
use super::kept;
use super::library::is_library;
use super::reference;
use super::scope;
use super::told_argument;
use super::told_return;
use crate::front::Unsupported;
use crate::mir;

/// A function a file declares, and the class that stands for its file's top, whose text it reads names in.
#[derive(Clone, Copy)]
pub(super) struct Free<'program> {
    pub(super) full: &'program [u8],
    pub(super) class: usize,
    pub(super) function: &'program Function<'program>,
}

/// Adds the functions the statements declare, those a condition guards too, and the class that stands for the file.
pub(super) fn find_functions<'program>(
    statements: &'program [Statement<'program>],
    unit: &Unit<'_, 'program>,
    classes: &mut Vec<Declared<'program>>,
    found: &mut Vec<Free<'program>>,
) {
    let mut declared = Vec::new();
    for statement in statements {
        walk(Node::Statement(statement), &mut declared);
    }
    if declared.is_empty() {
        return;
    }
    let class = classes.len();
    classes.push(Declared {
        file: unit.file,
        strict: unit.strict,
        name: b"",
        full: b"",
        unit: unit.place,
        members: &[],
        implements: Vec::new(),
        is_trait: false,
        class: None,
        anonymous: None,
        parent: None,
        enumeration: None,
        traits: Vec::new(),
        written: None,
        attributes: &[],
    });
    found.extend(declared.into_iter().map(|function| {
        let full = unit.names.resolve(&function.name).unwrap_or(function.name.value);

        Free { full, class, function }
    }));
}

fn walk<'program>(node: Node<'program, 'program>, found: &mut Vec<&'program Function<'program>>) {
    match node {
        Node::Function(function) => found.push(function),
        // A class's methods are its own.
        Node::Class(_) | Node::Interface(_) | Node::Trait(_) | Node::Enum(_) => {}
        _ => node.visit_children(&mut |child| walk(child, found)),
    }
}

impl<'program> Front<'program> {
    /// Reaches every declared function, where the program may call one by a string.
    pub(super) fn reach_functions_by_name(&mut self) {
        if !self.runs_text {
            return;
        }
        for place in 0..self.free.len() {
            let Free { full, class, .. } = self.free[place];
            if !self.never.contains(&self.classes[class].unit) {
                self.function_of(class, full);
            }
        }
    }

    /// The function a call's name finds: the one in the file's namespace, or else the global one.
    fn found_function(&self, call: &FunctionCall<'_>) -> Option<usize> {
        let Expression::Identifier(name) = call.function else {
            return None;
        };
        let unit = self.classes.get(self.text).and_then(|held| self.names.get(held.unit))?;
        let resolved = full_name(unit, name);
        let resolved = resolved.strip_prefix(b"\\").unwrap_or(resolved);
        let written = name.value();
        let global = (!written.contains(&b'\\')).then_some(written);
        let found = |name: &[u8]| self.free.iter().position(|free| free.full.eq_ignore_ascii_case(name));
        let place = found(resolved).or_else(|| global.and_then(found))?;
        // A global declaration never replaces PHP's own function, which its file guards it against.
        let full = self.free[place].full;
        let replaces =
            !full.contains(&b'\\') && (builtin(full, call.argument_list.arguments.len()).is_some() || is_library(full));

        (!replaces).then_some(place)
    }

    /// A call of a function a file declares and what it gives, or none where no file declares one of the name.
    pub(super) fn free_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &FunctionCall<'_>,
    ) -> Result<Option<(mir::Expression, Option<Kind>)>, Unsupported> {
        if self.script {
            return Ok(None);
        }
        let Some(Free { full, class, function }) = self.found_function(call).map(|place| self.free[place]) else {
            return Ok(None);
        };
        let (kinds, returns) = self.function_signature(class, function)?;
        let parameters = &function.parameter_list.parameters;
        let variadic = parameters.iter().last().filter(|last| last.ellipsis.is_some());
        let fixed = kinds.len() - usize::from(variadic.is_some());
        let written = call.argument_list.arguments.as_slice();
        let counts = self.counts(full);
        // A spread tells the function what it gives once it runs.
        let counted = counts && variadic.is_none() && !super::parameters::spreads(written);
        let past = if counted { written.get(kinds.len()..).unwrap_or_default() } else { &[] };
        let written = &written[..written.len() - past.len()];
        let (first, rest) = written.split_at(if variadic.is_some() { written.len().min(fixed) } else { written.len() });
        if super::parameters::spreads(first) {
            let list = &function.parameter_list;
            let (passed, before) = self.spread_passed(body, list, &kinds, full, (class, class), written, counts)?;
            let call = mir::Expression::Call(self.function_of(class, full), passed);

            return Ok(Some((after(before, call), returns)));
        }
        let (arguments, hoisted) = self.placed(expression, Some(&function.parameter_list), fixed, first)?;
        let given = arguments.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
        let mut passed = Vec::with_capacity(kinds.len());
        let from = body.back.len();
        for (position, (argument, parameter)) in arguments.into_iter().zip(parameters.iter()).enumerate() {
            let kind = kinds[position];
            if let Some(argument) = argument {
                let told = told_argument(full, parameter, position);
                passed.push(match parameter.ampersand {
                    Some(_) => {
                        let reached = vec![(&function.parameter_list, function.body.statements.as_slice())];
                        let kept = self.keeps(reached, position);
                        self.referenced_argument(body, parameter, argument, kept, &told)?
                    }
                    None => self.value_as(body, argument, kind, &told)?,
                });
                continue;
            }
            let Some(default) = &parameter.default_value else {
                return self.refuse(expression, "A call with fewer arguments than parameters");
            };
            // The default reads names as the function's own file does.
            let outer = self.enter((class, class));
            let value = match parameter.ampersand {
                Some(_) => self.kind(parameter, parameter.hint.as_ref()).and_then(|element| {
                    let value = self.standing(default.value, element)?;
                    Ok(Self::referenced_default(value, element.0))
                }),
                None => self.standing(default.value, kind),
            };
            self.enter(outer);
            passed.push(value?);
        }
        if let Some(last) = variadic {
            let rest = self
                .variadic(body, last, rest, (class, class), |position| told_argument(full, last, fixed + position))?;
            passed.push(rest);
        }

        if !hoisted.is_empty() {
            let referenced =
                |position: usize| parameters.iter().nth(position).is_some_and(|one| one.ampersand.is_some());
            self.hoisted(body, expression, &mut passed, &hoisted, &kinds, referenced)?;
        }
        let told = if counts {
            let kinds: Vec<_> = kinds.iter().map(|kind| kind.0).collect();
            Some(self.telling(body, &mut passed, &kinds, given + past.len(), past, variadic.is_some())?)
        } else {
            None
        };

        let call = mir::Expression::Call(self.function_of(class, full), passed);

        Ok(Some((after(told, Self::written_back(body, from, call)), returns)))
    }

    /// Whether a function of the name, in lower case, asks for its arguments by `asks`.
    pub(super) fn free_asks(&self, name: &[u8], asks: impl Fn(&Function<'_>) -> bool) -> bool {
        self.free.iter().any(|free| free.full.eq_ignore_ascii_case(name) && asks(free.function))
    }

    /// The parameter types and the return type of the function, none for `void`.
    fn function_signature(
        &mut self,
        class: usize,
        function: &Function<'_>,
    ) -> Result<(Vec<Kind>, Option<Kind>), Unsupported> {
        let outer = self.enter((class, class));
        let parameters = function
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter_kind(parameter))
            .collect::<Result<Vec<_>, _>>();
        let returns = match function.return_type_hint.as_ref().map(|hint| &hint.hint) {
            Some(Hint::Void(_)) => Ok(None),
            hint => self.kind(function, hint).map(Some),
        };
        self.enter(outer);

        Ok((parameters?, returns?))
    }

    /// The plain functions of the name, in any namespace.
    pub(super) fn free_reached(&self, name: &[u8]) -> Vec<kept::Reached<'program>> {
        self.free
            .iter()
            .filter(|free| {
                free.full.rsplit(|&byte| byte == b'\\').next().is_some_and(|last| last.eq_ignore_ascii_case(name))
            })
            .map(|free| (&free.function.parameter_list, free.function.body.statements.as_slice()))
            .collect()
    }

    /// The compiled function of the declaration of the name.
    pub(super) fn free_function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let found = self.free.iter().find(|free| free.class == class && free.full.eq_ignore_ascii_case(name));
        let Some(Free { full, function, .. }) = found.copied() else {
            return Err(self.unsupported("A call of a function no file declares"));
        };
        let (kinds, returns) = self.function_signature(class, function)?;
        let mut body = Body { returns, ..Body::default() };
        let mut statements = Vec::new();
        let parameters = function.parameter_list.parameters.iter().zip(&kinds);
        let mut taken = Vec::new();
        for (position, (parameter, kind)) in parameters.enumerate() {
            let local = self.store(&mut body, parameter, parameter.variable.name, *kind)?;
            Self::referenced_parameter(&mut body, parameter, local);
            taken.push(local);
            if let Some(mask) = self.parameter_check(parameter) {
                let told = told_argument(full, parameter, position);
                let checked = self.check(mask, mir::Expression::Local(local), &told);
                statements.push(mir::Statement::Set(local, checked));
            }
        }
        // A widened parameter takes a local of its own, after the ones the parameters are passed in.
        for parameter in function.parameter_list.parameters.iter() {
            self.widen(&mut body, parameter.variable.name, &mut statements);
        }
        let written = [full, b"()".as_slice()].concat();
        self.enclosing = Enclosing { class: Vec::new(), bound: false, written, ..Enclosing::default() };
        self.take_arguments(&mut body, Node::Function(function), None, taken, &mut statements);
        self.declare_unsettled(&mut body, &mut statements);
        self.declare_named(&mut body, Node::Function(function), &mut statements);
        reference::declare_kept(&mut body, &self.kept, &mut statements);
        let hint = function.return_type_hint.as_ref().map(|hint| &hint.hint);
        body.checked = self.check_of(hint);
        if let Some(hint) = hint {
            body.told = told_return(full, hint);
        }
        self.scoped = scope::runs_text(Node::Function(function));
        self.unsettle_listed(Node::Function(function))?;
        if self.scoped {
            scope::open(&mut body, Node::Function(function), &mut statements);
            reference::declare_statics(&mut body, function.body.statements.as_slice(), &mut statements);
        } else {
            let block = function.body.statements.as_slice();
            reference::declare_shared(&mut body, block, &mut statements);
            reference::declare_superglobals(&mut body, block.iter().map(Node::Statement), &mut statements);
        }
        for statement in function.body.statements.iter() {
            self.statement(&mut body, statement, &mut statements)?;
        }
        if body.returns.is_some() && !super::ends(&statements) {
            statements.push(self.fallen_off(full, hint));
        }

        Ok(mir::Function {
            asynchronous: false,
            // Past `::` with no class before it, the name is one a call by string finds.
            name: [b"::", full].concat(),
            parameters: kinds.len(),
            locals: body.locals,
            returns: returns.map(|kind| kind.0),
            yields: None,
            body: statements,
        })
    }

    /// The function as one that throws where it runs, for what this program does not compile yet.
    pub(super) fn refused_free_function(
        &mut self,
        class: usize,
        name: &[u8],
        unsupported: Unsupported,
    ) -> Result<mir::Function, Unsupported> {
        let found = self.free.iter().find(|free| free.class == class && free.full.eq_ignore_ascii_case(name));
        let Some(Free { full, function, .. }) = found.copied() else {
            return Err(unsupported);
        };
        let (kinds, returns) = self.function_signature(class, function)?;
        let mut body = Body { returns, ..Body::default() };
        for kind in &kinds {
            body.temporary(*kind);
        }
        let message = [unsupported.construct.as_bytes(), b" is not compiled yet, in ", full, b"."].concat();
        let line = self.line_refused(&unsupported, function);
        let thrown = self.error_made(b"Error", line, mir::Expression::Text(message))?;

        Ok(mir::Function {
            asynchronous: false,
            name: [b"::", full].concat(),
            parameters: kinds.len(),
            locals: body.locals,
            returns: returns.map(|kind| kind.0),
            yields: None,
            body: vec![mir::Statement::Throw(thrown)],
        })
    }

    /// The class that holds what each function takes of a call by name: one with no name, which no code asks for.
    pub(super) fn functions_taken(&mut self) -> Result<Option<mir::Class>, Unsupported> {
        let mut signatures = Vec::new();
        for place in 0..self.free.len() {
            let Free { full, class, function } = self.free[place];
            let held =
                self.called.iter().position(|(called, name, _)| *called == class && name.eq_ignore_ascii_case(full));
            let Some(held) = held else {
                continue;
            };
            let (kinds, _) = self.function_signature(class, function)?;
            let outer = self.enter((class, class));
            let written = self.classes[class].full.to_vec();
            let statements = function.body.statements.as_slice();
            let taken = self.taken_of(&written, &function.parameter_list, statements, kinds);
            self.enter(outer);
            match taken {
                Ok(found) => signatures.push((mir::FunctionId(self.first + held), found)),
                Err(_) if self.stubs => {}
                Err(unsupported) => return Err(unsupported),
            }
        }
        if signatures.is_empty() {
            return Ok(None);
        }

        Ok(Some(mir::Class {
            keyed: None,
            name: Vec::new(),
            fields: Vec::new(),
            late: Vec::new(),
            methods: Vec::new(),
            cases: Vec::new(),
            exception: None,
            cyclic: false,
            shared: false,
            numbered: false,
            json: None,
            writes: None,
            value: None,
            properties: Vec::new(),
            inherited: Vec::new(),
            parent: Vec::new(),
            above: Vec::new(),
            destructs: false,
            interface: true,
            case_of: None,
            restricted: Vec::new(),
            signatures,
            uses: Vec::new(),
            described: Vec::new(),
        }))
    }
}
