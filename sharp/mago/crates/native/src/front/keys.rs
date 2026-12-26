//! A `Method` or a `Property` as a key of a `Map` or an element of a `Set`, spec section 25: two are one key when they
//! name one member in the class that declares it, so the table holds the text that names it. What gives the keys back
//! is not compiled, since the table holds no object of them.

use mago_syntax::cst::Expression;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Tables;
use crate::mir;
use crate::mir::Type;

/// What stands between the class and the name in the text of the member `kind` is, or none for another type.
pub(super) fn separator(kind: &Concrete) -> Option<(&'static str, &'static [u8])> {
    let Concrete::Object(instance) = kind else {
        return None;
    };
    match instance.class.as_slice() {
        b"sharp\\method" => Some(("key of a `Method`", b"::")),
        b"sharp\\property" => Some(("key of a `Property`", b"::$")),
        _ => None,
    }
}

/// Whether a `Set` of these is a key: the table holds the text of its elements in order, so two `Set`s of the same
/// elements are one key. What gives the keys back is not compiled, since the table holds no `Set`.
pub(super) fn is_set(kind: &Concrete) -> bool {
    matches!(kind, Concrete::Set(element) if matches!(element.kind(), Type::Int | Type::Text))
}

/// Whether the table holds a text that stands for each key of this type.
pub(super) fn written(kind: &Concrete) -> bool {
    is_set(kind) || separator(kind).is_some()
}

impl Front<'_, '_> {
    /// Whether `expression` is a `Map` or a `Set` whose keys the table holds as a text that stands for them.
    pub(super) fn keyed_by_members(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let found = match self.concrete(self.checked.types().expression_type(expression), body.arguments) {
            Some(Concrete::Nullable(held)) => Some(*held),
            found => found,
        };
        match found {
            Some(Concrete::Map(key, _)) => written(&key),
            Some(Concrete::Set(element)) => written(&element),
            _ => false,
        }
    }

    /// The text a table holds for `expression` where it is a member written where a key is, or none where it is none.
    pub(super) fn member_key(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, super::Unsupported> {
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);
        if found.as_ref().is_some_and(is_set) {
            let set = self.expression(body, expression)?;

            return Ok(Some(mir::Expression::Runtime("sharp_set_key", Type::Text, vec![set])));
        }
        let Some(found @ Concrete::Object(_)) = found else {
            return Ok(None);
        };
        let Some((what, between)) = separator(&found) else {
            return Ok(None);
        };
        let Concrete::Object(instance) = found else {
            return Ok(None);
        };
        let function = match body.tables.reflection(what) {
            Some(function) => Some(function),
            None => self.member_key_function(body.tables, &instance, what, between),
        };
        let Some(function) = function else {
            return Ok(None);
        };
        let member = self.expression(body, expression)?;

        Ok(Some(mir::Expression::Call(function, vec![member])))
    }

    fn member_key_function(
        &self,
        tables: &Tables,
        instance: &Instance,
        what: &'static str,
        between: &[u8],
    ) -> Option<mir::FunctionId> {
        self.method_of(tables, instance, CONSTRUCTOR, Vec::new())?;
        let class = self.info(tables, instance)?;
        let field = |name: &[u8]| {
            let (index, _) = class.fields.get(name)?;

            Some(mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class.id, *index))
        };
        let parts = vec![field(b"declaringClass")?, mir::Expression::Text(between.to_vec()), field(b"name")?];

        Some(tables.reflecting(what, 1, vec![Type::Object], Type::Text, mir::Expression::Join(parts)))
    }
}
