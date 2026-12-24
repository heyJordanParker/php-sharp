//! `typeof`: the class value, held as the text that names the type, so two of one type are equal. A class is named by
//! its whole name in lowercase, which no other class has.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::TypeOf;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use super::Written;
use crate::mir;
use crate::mir::Type;

impl<'program> Front<'_, 'program> {
    pub(super) fn type_of_value(
        &self,
        body: &Body<'_>,
        expression: &Expression<'program>,
        type_of: &TypeOf<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        // A class named alone needs no type read, so a class the program declares nothing of has one too.
        if let Hint::Identifier(name) = &type_of.r#type
            && !scope.iter().any(|parameter| parameter == name.value())
            && self.checked.names().resolve(name).is_some()
        {
            return Ok(mir::Expression::Text(self.checked.names().get(name).to_ascii_lowercase()));
        }
        let written = self.written(&type_of.r#type, &scope)?;
        // A class value's text is its class's, and a `string`'s is not kept apart from it.
        let found = match written {
            Written::Value(Type::Text) if !matches!(type_of.r#type, Hint::String(_)) => None,
            written => written.with(body.arguments),
        };
        let Some(text) = found.as_ref().and_then(type_text) else {
            return self.refuse(expression, "A `typeof` of this type");
        };

        Ok(mir::Expression::Text(text))
    }
}

/// The text that names the type, or none for one that has no text here.
fn type_text(found: &Concrete) -> Option<Vec<u8>> {
    let wrapped = |name: &[u8], arguments: &[&Concrete]| {
        let arguments = arguments.iter().copied().map(type_text).collect::<Option<Vec<_>>>()?;

        Some([name, b"<", &arguments.join(&b", "[..]), b">"].concat())
    };

    match found {
        Concrete::Value(Type::Int) => Some(b"int".to_vec()),
        Concrete::Value(Type::Float) => Some(b"float".to_vec()),
        Concrete::Value(Type::Bool) => Some(b"bool".to_vec()),
        Concrete::Value(Type::Text) => Some(b"string".to_vec()),
        Concrete::Value(Type::Mixed) => Some(b"Any".to_vec()),
        Concrete::Object(instance) if instance.arguments.is_empty() => Some(instance.class.clone()),
        Concrete::Object(instance) => wrapped(&instance.class, &instance.arguments.iter().collect::<Vec<_>>()),
        Concrete::List(element) => wrapped(b"List", &[element]),
        Concrete::Set(element) => wrapped(b"Set", &[element]),
        Concrete::Map(key, value) => wrapped(b"Map", &[key, value]),
        Concrete::Nullable(held) => Some([type_text(held)?.as_slice(), b"?"].concat()),
        _ => None,
    }
}
