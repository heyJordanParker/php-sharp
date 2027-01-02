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
use super::Instance;
use super::Specialization;
use super::Unsupported;
use super::Use;
use super::Written;
use crate::mir;
use crate::mir::Type;

pub(super) type Declarations = HashMap<Vec<u8>, Declared>;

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
            let named = Instance { class: class.to_ascii_lowercase(), arguments: Vec::new() };
            self.used.borrow_mut().insert(Specialization(Use::Named(Concrete::Object(named))));

            return Ok(mir::Expression::Text(spelled(&tables.templates, &tables.interfaces, class)));
        }
        // In an object's method, `Self` is the class of the object.
        if let Hint::Self_(_) = &type_of.r#type
            && let Some((this, _)) = &body.this
        {
            return Ok(mir::Expression::ClassOf(Box::new(mir::Expression::Local(*this))));
        }
        // The text the checker's type has is the one every build writes, but for a type parameter's, whose argument
        // is known only here.
        let checked = self.checked.types().tested_type(&type_of.r#type).and_then(class_value);
        // A union of built-in types holds a value of any type, so its text is read from how it is written.
        if matches!(type_of.r#type, Hint::Union(_)) {
            let Some(text) = self.union_text(body, &type_of.r#type, &scope)? else {
                return self.refuse(expression, "A `typeof` of this union");
            };

            return Ok(mir::Expression::Text(checked.unwrap_or(text)));
        }
        let written = match self.written(&type_of.r#type, &scope) {
            Ok(written) => Some(written),
            Err(unsupported) if checked.is_none() => return Err(unsupported),
            Err(_) => None,
        };
        // A class value's text is its class's, and a `string`'s is not kept apart from it.
        let found = written.and_then(|written| match written {
            Written::Value(Type::Text) if !matches!(type_of.r#type, Hint::String(_)) => None,
            written => written.with(body.arguments),
        });
        if let Some(found) = &found {
            self.used.borrow_mut().insert(Specialization(Use::Named(found.clone())));
        }
        // A generic class that only a `typeof` names is made too, so the program holds its class's record.
        if let Some(Concrete::Object(instance)) = &found
            && !instance.arguments.is_empty()
        {
            if tables.interfaces.contains_key(&instance.class) {
                self.used.borrow_mut().insert(Specialization(Use::Class(instance.clone())));
            } else {
                self.info(tables, instance);
            }
        }
        let read = || found.as_ref().and_then(|found| type_text(&tables.templates, &tables.interfaces, found));
        let Some(text) = checked.or_else(read) else {
            return self.refuse(expression, "A `typeof` of this type");
        };

        Ok(mir::Expression::Text(text))
    }

    /// The text of the class value of the type the declaration's type `hint` writes, or none for one that names a type
    /// parameter.
    pub(super) fn hint_text(&self, hint: &Hint<'program>) -> Option<Vec<u8>> {
        self.checked.types().declared_text(hint).and_then(class_value)
    }

    /// The members of the union `hint`, in the order PHP# names them, or none where a member has no text here.
    fn union_text(
        &self,
        body: &Body<'_>,
        hint: &Hint<'program>,
        scope: &[Vec<u8>],
    ) -> Result<Option<Vec<u8>>, Unsupported> {
        let mut members = Vec::new();
        let mut pending = vec![hint];
        while let Some(member) = pending.pop() {
            match member {
                Hint::Union(union) => pending.extend([union.left, union.right]),
                Hint::Parenthesized(inner) => pending.push(inner.hint),
                member => {
                    let found = self.written(member, scope)?.with(body.arguments);
                    let text =
                        found.and_then(|found| type_text(&body.tables.templates, &body.tables.interfaces, &found));
                    let Some(text) = text else {
                        return Ok(None);
                    };
                    members.push(text);
                }
            }
        }
        members.sort();
        members.dedup();

        Ok(Some(members.join(&b'|')))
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
        // `EnumCase` holds its case as an `Object`, whose table has its class value.
        let held = self.checked.file().is_standard_library && self.type_of(body, value)? == Type::Object;
        if !held && found.and_then(|found| type_text(&tables.templates, &tables.interfaces, &found)).is_none() {
            return self.refuse(expression, "A `Class.of` of a value of this type");
        }

        Ok(mir::Expression::ClassOf(Box::new(self.expression(body, value)?)))
    }
}

/// The checker's PHP# text `written` as a class value holds it, a class by its name as PHP writes it, or none for one
/// that names a type parameter.
fn class_value(written: String) -> Option<Vec<u8>> {
    let parameter = written.contains(['$', '#']);
    let held = written.into_bytes().into_iter().map(|byte| if byte == b'.' { b'\\' } else { byte });

    (!parameter).then(|| held.collect())
}

/// The name PHP writes for the class or interface `class`, in its declared case, from any spelling of it.
pub(super) fn spelled(templates: &Declarations, interfaces: &Declarations, class: &[u8]) -> Vec<u8> {
    let key = class.to_ascii_lowercase();
    match templates.get(&key).or_else(|| interfaces.get(&key)) {
        // A declaration keeps its name as PHP# writes it, with `.` between its parts.
        Some(declared) => declared.name.iter().map(|byte| if *byte == b'.' { b'\\' } else { *byte }).collect(),
        // A collection named alone is the built-in type, which has no namespace.
        None if matches!(key.as_slice(), b"sharp\\list" | b"sharp\\map" | b"sharp\\set") => {
            class[b"sharp\\".len()..].to_vec()
        }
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
        Concrete::Value(Type::Mixed) => Some(b"Any?".to_vec()),
        Concrete::Value(Type::Object) => Some(b"Object".to_vec()),
        Concrete::Object(instance) => {
            let name = spelled(templates, interfaces, &instance.class);
            if instance.arguments.is_empty() {
                return Some(name);
            }

            wrapped(&name, &instance.arguments.iter().collect::<Vec<_>>())
        }
        Concrete::Either(parts) => {
            let parts = parts.iter().map(text).collect::<Option<Vec<_>>>()?;

            Some(parts.join(&b" | "[..]))
        }
        Concrete::Both(parts) => {
            let parts = parts.iter().map(|part| text(&Concrete::Object(part.clone()))).collect::<Option<Vec<_>>>()?;

            Some(parts.join(&b" & "[..]))
        }
        Concrete::List(element) => wrapped(b"List", &[element]),
        Concrete::Set(element) => wrapped(b"Set", &[element]),
        Concrete::Map(key, value) => wrapped(b"Map", &[key, value]),
        // `Any?` is nullable already.
        Concrete::Nullable(held) if matches!(**held, Concrete::Value(Type::Mixed)) => text(held),
        // A type parameter's text ends with its bound, so its own `?` follows parentheses.
        Concrete::Nullable(held) if matches!(&**held, Concrete::Object(parameter) if parameter.class.contains(&b' ')) => {
            Some([b"(", text(held)?.as_slice(), b")?"].concat())
        }
        Concrete::Nullable(held) => Some([text(held)?.as_slice(), b"?"].concat()),
        Concrete::Function(returns, parameters, effects) => {
            let returns = match returns {
                Some(returns) => text(returns)?,
                None => b"void".to_vec(),
            };
            let parameters = parameters.iter().map(text).collect::<Option<Vec<_>>>()?;

            let listed = effects.join(&b", "[..]);
            let uses = if listed.is_empty() { listed } else { [b" uses ".as_slice(), &listed].concat() };

            Some([b"Function<", returns.as_slice(), b"(", &parameters.join(&b", "[..]), b")", &uses, b">"].concat())
        }
        Concrete::Tuple(elements) => {
            let elements = elements.iter().map(text).collect::<Option<Vec<_>>>()?;

            Some([b"[", elements.join(&b", "[..]).as_slice(), b"]"].concat())
        }
        Concrete::Async(Some(gives)) => wrapped(b"Sharp\\Async", &[gives]),
        Concrete::Async(None) => Some(b"Sharp\\Async<void>".to_vec()),
        Concrete::Nothing => Some(b"void".to_vec()),
        Concrete::Iterable(element) => wrapped(b"Iterable", &[element]),
        Concrete::Value(_) => None,
    }
}
