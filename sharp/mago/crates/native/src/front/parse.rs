//! `List<T>.parse`, `Map<K, V>.parse` and `Set<T>.parse`: the collection a value of any type holds, or each part that
//! doesn't fit, as a `Result`, spec section 10.

use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Unsupported;
use super::any::any_shape;
use crate::mir;
use crate::mir::Type;

impl Front<'_, '_> {
    /// Whether `class` is `List`, `Map` or `Set`.
    pub(super) fn names_collection(&self, class: &Expression<'_>) -> bool {
        let name = match class {
            Expression::Identifier(name) => name,
            Expression::ConstantAccess(access) => &access.name,
            _ => return false,
        };
        let name = self.checked.names().get(name).to_ascii_lowercase();

        matches!(name.as_slice(), b"sharp\\list" | b"sharp\\map" | b"sharp\\set")
    }

    /// The `Result` the call of `parse` gives, which is `Ok` of the collection or `Err` of a `ParseError`.
    pub(super) fn parsed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: &ArgumentList<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut given = arguments.arguments.iter();
        let (Some(Argument::Positional(value)), None) = (given.next(), given.next()) else {
            return self.refuse(expression, "A `parse` with named arguments");
        };
        let tables = body.tables;
        let read = self.class_of(body, expression).and_then(|result| result.arguments.into_iter().next());
        let shape = read.as_ref().filter(|read| parses(read)).and_then(any_shape);
        let (Some(read), Some(shape)) = (read, shape) else {
            return self.refuse(expression, "A `parse` into a collection of these values");
        };
        let ok = self.data_case(body, expression, b"sharp\\result", b"Ok");
        let err = self.data_case(body, expression, b"sharp\\result", b"Err");
        let error = Instance { class: b"sharp\\parseerror".to_vec(), arguments: Vec::new() };
        let (Some((ok, _)), Some((err, _)), Some(error_class)) = (ok, err, self.info(tables, &error)) else {
            return self.refuse(expression, "A `parse` without the library's `Result`");
        };
        let ok_instance = case_of(b"ok", &ok.arguments);
        let err_instance = case_of(b"err", &err.arguments);
        let (Some(ok_made), Some(err_made), Some(error_made)) = (
            self.method_of(tables, &ok_instance, CONSTRUCTOR, Vec::new()),
            self.method_of(tables, &err_instance, CONSTRUCTOR, Vec::new()),
            self.method_of(tables, &error, CONSTRUCTOR, Vec::new()),
        ) else {
            return self.refuse(expression, "A `parse` without the library's `Result`");
        };
        let value = self.expression_as(body, value.value, Some(Type::Mixed))?;
        let collection = body.temporary(read.kind());
        let problems = body.temporary(Type::Table { text: true, values: mir::Element::Counted });
        let fits = mir::Expression::Parsed(shape, Box::new(value), collection, problems);
        let fitted = mir::Expression::New(ok.id, ok_made.id, vec![mir::Expression::Local(collection)]);
        let failure = mir::Expression::New(error_class.id, error_made.id, vec![mir::Expression::Local(problems)]);
        let failed = mir::Expression::New(err.id, err_made.id, vec![failure]);

        Ok(mir::Expression::Conditional(Box::new(fits), Box::new(fitted), Box::new(failed)))
    }
}

/// The class of `Result`'s case `name`, with the case's type arguments.
fn case_of(name: &[u8], arguments: &[(Vec<u8>, Concrete)]) -> Instance {
    Instance {
        class: [b"sharp\\result\\", name].concat(),
        arguments: arguments.iter().map(|(_, argument)| argument.clone()).collect(),
    }
}

/// Whether `sharp_parse` reads the collection: no object, a `Map` of `string` keys, and a `Set` of `int`s or `string`s.
fn parses(kind: &Concrete) -> bool {
    match kind {
        Concrete::List(element) => element_parses(element),
        Concrete::Map(key, value) => key.kind() == Type::Text && element_parses(value),
        Concrete::Set(element) => matches!(**element, Concrete::Value(Type::Int | Type::Text)),
        _ => false,
    }
}

fn element_parses(kind: &Concrete) -> bool {
    match kind {
        Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text | Type::Mixed) => true,
        Concrete::Nullable(held) => element_parses(held),
        held => parses(held),
    }
}
