//! `typeof` and `Class.of`: the class value, held as the text that names the type, so two of one type are equal. A class
//! is named by its whole name as PHP writes it, `App\Orders\Counted`, by which plain PHP finds the class.

use mago_hash::HashMap;

use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::TypeOf;

use super::Body;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Unsupported;
use super::Written;
use crate::mir;
use crate::mir::Type;

type Declarations = HashMap<Vec<u8>, Declared>;

impl<'program> Front<'_, 'program> {
    pub(super) fn type_of_value(
        &self,
        body: &Body<'_>,
        expression: &Expression<'program>,
        type_of: &TypeOf<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        // A class named alone needs no type read, so a class the program declares nothing of has one too.
        if let Hint::Identifier(name) = &type_of.r#type
            && !scope.iter().any(|parameter| parameter == name.value())
            && self.checked.names().resolve(name).is_some()
        {
            let class = self.checked.names().get(name);
            return Ok(mir::Expression::Text(spelled(&tables.templates, &tables.interfaces, class)));
        }
        let written = self.written(&type_of.r#type, &scope)?;
        // A class value's text is its class's, and a `string`'s is not kept apart from it.
        let found = match written {
            Written::Value(Type::Text) if !matches!(type_of.r#type, Hint::String(_)) => None,
            written => written.with(body.arguments),
        };
        let Some(text) = found.as_ref().and_then(|found| type_text(&tables.templates, &tables.interfaces, found))
        else {
            return self.refuse(expression, "A `typeof` of this type");
        };

        Ok(mir::Expression::Text(text))
    }

    /// `Class.of(value)`: the class value of the object `value` holds, read from the table the object points to.
    pub(super) fn class_of_value(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        value: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let found = self.class_of(body, value).map(Concrete::Object);
        if found.and_then(|found| type_text(&tables.templates, &tables.interfaces, &found)).is_none() {
            return self.refuse(expression, "A `Class.of` of a value of this type");
        }

        Ok(mir::Expression::ClassOf(Box::new(self.expression(body, value)?)))
    }
}

/// The name PHP writes for the class or interface `class`, in its declared case, from any spelling of it.
fn spelled(templates: &Declarations, interfaces: &Declarations, class: &[u8]) -> Vec<u8> {
    let key = class.to_ascii_lowercase();
    match templates.get(&key).or_else(|| interfaces.get(&key)) {
        // A declaration keeps its name as PHP# writes it, with `.` between its parts.
        Some(declared) => declared.name.iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte }).collect(),
        None => class.to_vec(),
    }
}

/// The text that names the type, or none for one that has no text here.
pub(super) fn type_text(templates: &Declarations, interfaces: &Declarations, found: &Concrete) -> Option<Vec<u8>> {
    let text = |found: &Concrete| type_text(templates, interfaces, found);
    let wrapped = |name: &[u8], arguments: &[&Concrete]| {
        let arguments = arguments.iter().copied().map(text).collect::<Option<Vec<_>>>()?;

        Some([name, b"<", &arguments.join(&b", "[..]), b">"].concat())
    };

    match found {
        Concrete::Value(Type::Int) => Some(b"int".to_vec()),
        Concrete::Value(Type::Float) => Some(b"float".to_vec()),
        Concrete::Value(Type::Bool) => Some(b"bool".to_vec()),
        Concrete::Value(Type::Text) => Some(b"string".to_vec()),
        Concrete::Value(Type::Mixed) => Some(b"Any".to_vec()),
        Concrete::Object(instance) => {
            let name = spelled(templates, interfaces, &instance.class);
            if instance.arguments.is_empty() {
                return Some(name);
            }

            wrapped(&name, &instance.arguments.iter().collect::<Vec<_>>())
        }
        Concrete::List(element) => wrapped(b"List", &[element]),
        Concrete::Set(element) => wrapped(b"Set", &[element]),
        Concrete::Map(key, value) => wrapped(b"Map", &[key, value]),
        Concrete::Nullable(held) => Some([text(held)?.as_slice(), b"?"].concat()),
        _ => None,
    }
}
