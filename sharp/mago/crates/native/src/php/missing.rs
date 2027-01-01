//! A class that no file declares, or one that extends or implements such a class. It loads in no program, so what
//! makes or calls it throws PHP's `Error` where it runs.

use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::Modifier;

use super::Body;
use super::Front;
use super::Unsupported;
use super::full_name;
use crate::mir;
use crate::mir::Type;

/// The class of the runtime whose `of` throws what PHP does for a class it can't load.
const THROWER: &[u8] = b"SharpMissing";

/// The class of the runtime whose `of` throws what PHP does for a call of a method with no body.
const ABSTRACT: &[u8] = b"SharpAbstract";

/// The namespaces PHP declares classes of its own in. A name in one of them, or in none, may be a class of PHP's that
/// no program here has yet, which the build refuses.
const OF_PHP: [&[u8]; 6] = [b"BcMath", b"Dom", b"FFI", b"Pdo", b"Random", b"Uri"];

/// The name, where no package could be missing it from PHP itself.
fn of_a_package(full: &[u8]) -> Option<&[u8]> {
    let full = full.strip_prefix(b"\\").unwrap_or(full);
    let at = full.iter().position(|&byte| byte == b'\\')?;

    (!OF_PHP.iter().any(|namespace| full[..at].eq_ignore_ascii_case(namespace))).then_some(full)
}

impl<'program> Front<'program> {
    pub(super) fn name_written(&self, name: &Identifier<'program>) -> Option<&'program [u8]> {
        let unit = self.classes.get(self.text)?.unit;

        Some(full_name(self.names.get(unit)?, name))
    }

    /// Whether the name is of a class or an interface of the program, which the program declares and no file, or of the
    /// trait that holds an interface's default bodies.
    pub(super) fn of_program(&self, name: &[u8]) -> bool {
        let name = name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase();
        let interface = name.strip_suffix(b"\\defaults").unwrap_or(&name).to_vec();

        self.outside.classes.contains(&name) || self.outside.classes.contains(&interface)
    }

    /// The first class it extends or implements, or trait it uses, or theirs, that no file declares, where one of them
    /// is a package's.
    pub(super) fn unloadable(&self, declared: usize) -> Option<&'program [u8]> {
        self.closure(declared).into_iter().find_map(|at| {
            let held = &self.classes[at];
            let above = held.parent.iter().chain(&held.implements).chain(&held.traits);
            let missing = above.filter(|name| self.class_named(name).is_none() && !self.of_program(name));
            let missing: Vec<&'program [u8]> = missing.copied().collect();
            let first = missing.first()?;

            missing.iter().any(|name| of_a_package(name).is_some()).then(|| first.strip_prefix(b"\\").unwrap_or(first))
        })
    }

    /// A method of a class no program loads, which nothing reaches but the build of the method itself.
    pub(super) fn never_loaded(
        &mut self,
        class: usize,
        name: &[u8],
        missing: &[u8],
    ) -> Result<mir::Function, Unsupported> {
        self.enter((class, class));
        let statements = vec![self.not_found(missing)?];
        // A call through an interface passes what the method takes, and reads what it gives.
        let method = self.find_method(class, super::body_of(name));
        if let Some((method, (kinds, returns))) =
            method.and_then(|method| Some((method, self.signature(class, method).ok()?)))
        {
            let mut body = Body { returns, ..Body::default() };
            if !method.modifiers.iter().any(Modifier::is_static) {
                body.temporary((Type::Object, Some(class)));
            }
            for kind in &kinds {
                body.temporary(*kind);
            }
            let parameters = body.locals.len();

            return Ok(self.written(class, name, parameters, body, returns, statements));
        }

        Ok(mir::Function {
            asynchronous: false,
            name: [self.classes[class].full, b"::", name].concat(),
            parameters: 0,
            locals: Vec::new(),
            returns: None,
            yields: None,
            body: statements,
        })
    }

    /// As `missing`, for a constant or a case of the class. PHP asks for no class where its name alone is read.
    pub(super) fn missing_holder(
        &mut self,
        access: &ClassConstantAccess<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let named = matches!(&access.constant, ClassLikeConstantSelector::Identifier(name) if name.value.eq_ignore_ascii_case(b"class"));

        if self.script || named { Ok(None) } else { self.missing(access.class) }
    }

    /// Throws PHP's `Error` for the class no program loads.
    pub(super) fn not_found(&mut self, class: &[u8]) -> Result<mir::Statement, Unsupported> {
        let Some(thrower) = self.class_named(THROWER) else {
            return Err(self.unsupported("A class that no file declares"));
        };
        self.raises = true;
        let thrown = vec![mir::Expression::Text(class.to_vec())];

        Ok(mir::Statement::Evaluate(mir::Expression::Call(self.function_of(thrower, b"of"), thrown)))
    }

    /// What a call of a method with no body runs, which is PHP's `Error`.
    pub(super) fn abstract_called(&mut self, class: usize, method: &[u8]) -> Result<mir::Expression, Unsupported> {
        let Some(thrower) = self.class_named(ABSTRACT) else {
            return Err(self.unsupported("A class that no file declares"));
        };
        self.raises = true;
        let named = [self.classes[class].full, b"::", method].concat();
        let call = mir::Expression::Call(self.function_of(thrower, b"of"), vec![mir::Expression::Text(named)]);
        let thrown = vec![mir::Statement::Evaluate(call)];
        let nothing = Box::new(mir::Expression::Null(Type::Mixed));

        Ok(mir::Expression::Around(thrown, nothing, Vec::new()))
    }

    /// Whether the expression is `$value instanceof Name` of a class no program loads, which no value is.
    pub(super) fn is_of_nothing(&self, expression: &Expression<'_>) -> bool {
        let Expression::Binary(binary) = expression else {
            return false;
        };
        let Expression::Identifier(name) = binary.rhs else {
            return false;
        };

        if !matches!(binary.operator, BinaryOperator::Instanceof(_)) || self.class_at(name).is_some() {
            return false;
        }
        let Some(unit) = self.classes.get(self.text).and_then(|class| self.names.get(class.unit)) else {
            return false;
        };

        of_a_package(full_name(unit, name)).is_some()
    }

    /// What `new` and `::` of an expression that names a class no program loads run, which is PHP's `Error`.
    pub(super) fn missing(&mut self, class: &Expression<'_>) -> Result<Option<mir::Expression>, Unsupported> {
        let Expression::Identifier(name) = class else {
            return Ok(None);
        };
        let missing = match self.class_at(name) {
            Some(declared) => self.unloadable(declared),
            None => self.name_written(name).and_then(of_a_package),
        };
        let Some(missing) = missing else {
            return Ok(None);
        };
        let thrown = vec![self.not_found(missing)?];
        let nothing = Box::new(mir::Expression::Null(Type::Mixed));

        Ok(Some(mir::Expression::Around(thrown, nothing, Vec::new())))
    }
}
