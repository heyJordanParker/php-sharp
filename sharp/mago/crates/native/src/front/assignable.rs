//! `Class<T>.isAssignableTo(other)`: whether a value of the type one class value holds fits the type another holds,
//! spec section 25. It answers for a class of the program and for a collection asked for `Iterable<Any?>`.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Tables;
use super::Unsupported;
use super::attributes::answers_to;
use super::members::classes;
use super::members::thrown;
use super::reflect::by_text;
use crate::mir;
use crate::mir::Type;

const ASSIGNABLE: &str = "isAssignable";
const DECLARED_CLASS: &str = "isAssignable::declared";

const GIVEN: mir::Local = mir::Local(0);
const WANTED: mir::Local = mir::Local(1);

impl<'program> Front<'program, '_> {
    /// What `Internal.isAssignable(type, other)` gives.
    pub(super) fn assignable(
        &self,
        body: &mut Body<'_>,
        given: &Expression<'program>,
        wanted: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let values = vec![self.expression(body, given)?, self.expression(body, wanted)?];
        let function = match body.tables.reflection(ASSIGNABLE) {
            Some(function) => function,
            None => self.assignable_function(body.tables),
        };

        Ok(mir::Expression::Call(function, values))
    }

    fn assignable_function(&self, tables: &Tables) -> mir::FunctionId {
        let declared = self.declared_class_function(tables);
        let unread = || thrown("`isAssignableTo` of these types is not compiled yet.", Type::Bool);
        let is = |text: &[u8]| {
            let text = Box::new(mir::Expression::Text(text.to_vec()));
            let wanted = Box::new(mir::Expression::Local(WANTED));

            mir::Expression::Binary(mir::Binary::Equal, Type::Text, wanted, text)
        };
        let either = |first, second| mir::Expression::Or(Box::new(first), Box::new(second));
        let when = |condition, then, otherwise| {
            mir::Expression::Conditional(Box::new(condition), Box::new(then), Box::new(otherwise))
        };
        // A class fits what it is, extends and implements, each also with null, and no other class of the program.
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            if !instance.arguments.is_empty() {
                continue;
            }
            let fits = answers_to(tables, &instance.class).into_iter().flat_map(|class| {
                let nullable = [class.as_slice(), b"?"].concat();

                [(class, mir::Expression::Bool(true)), (nullable, mir::Expression::Bool(true))]
            });
            let other = mir::Expression::Call(declared, vec![mir::Expression::Local(WANTED)]);
            let other = when(other, mir::Expression::Bool(false), unread());
            arms.push((text, by_text(fits.collect(), WANTED, &other)));
        }
        let collection =
            mir::Expression::Runtime("sharp_is_collection_class", Type::Bool, vec![mir::Expression::Local(GIVEN)]);
        let iterable = mir::Expression::And(Box::new(is(b"Iterable<Any?>")), Box::new(collection));
        let found = by_text(arms, GIVEN, &when(iterable, mir::Expression::Bool(true), unread()));
        let same = mir::Expression::Binary(
            mir::Binary::Equal,
            Type::Text,
            Box::new(mir::Expression::Local(GIVEN)),
            Box::new(mir::Expression::Local(WANTED)),
        );
        let found = when(either(is(b"Any?"), same), mir::Expression::Bool(true), found);

        tables.reflecting(ASSIGNABLE, 2, vec![Type::Text, Type::Text], Type::Bool, found)
    }

    /// Whether a text names a class of the program, with or without null.
    fn declared_class_function(&self, tables: &Tables) -> mir::FunctionId {
        let named = classes(tables).into_iter().filter(|(instance, _)| instance.arguments.is_empty());
        let arms = named.flat_map(|(_, text)| {
            let nullable = [text.as_slice(), b"?"].concat();

            [(text, mir::Expression::Bool(true)), (nullable, mir::Expression::Bool(true))]
        });
        let found = by_text(arms.collect(), mir::Local(0), &mir::Expression::Bool(false));

        tables.reflecting(DECLARED_CLASS, 1, vec![Type::Text], Type::Bool, found)
    }
}
