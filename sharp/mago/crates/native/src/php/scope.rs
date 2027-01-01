//! What a method shares with the code around it: a class's static properties, and the scope of the text it runs.
//! `eval` and `include` run in the method's scope: they read and write its variables, and reach `$this` and what its
//! class may use.
//!
//! Such a method holds each variable as a value of any type, and an array of them by name. A call that runs text fills
//! the array, hands it over in a slot, and reads each variable back from the array the text leaves there.

use std::rc::Rc;

use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Construct;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;

use super::ARRAY;
use super::Body;
use super::Field;
use super::Front;
use super::Unsupported;
use super::Value;
use super::boxed;
use super::visit_code;
use crate::mir;
use crate::mir::Type;

/// The function that gives the object of a class's static properties, setting their first values before the first read.
/// No method has the name.
pub(super) const STATICS: &[u8] = b"static properties";

/// The start of the name of the function that reads a static property, or writes it where `=` follows the property's
/// name, for the text that runs and finds the class by its name. No method has the name.
pub(super) const STATIC_PROPERTY: &[u8] = b"static$";

/// The field of that object that says whether the first values are set. No property has the name.
pub(super) fn started(declared_by: &[u8]) -> Rc<Field<'_>> {
    Rc::new(Field {
        name: b"",
        kind: (Type::Bool, None),
        default: None,
        text: 0,
        public: false,
        private: true,
        writers: 0,
        declared_by,
        check: None,
        written: Vec::new(),
        classes: Vec::new(),
    })
}

/// The field that keeps one `static` variable, which holds nothing until the statement first runs. No property has the
/// name.
pub(super) fn kept(declared_by: &[u8]) -> Rc<Field<'_>> {
    Rc::new(Field {
        name: b"",
        kind: (Type::Object, None),
        default: None,
        text: 0,
        public: false,
        private: true,
        writers: 0,
        declared_by,
        check: None,
        written: Vec::new(),
        classes: Vec::new(),
    })
}

/// The locals a method that runs text holds its scope in.
#[derive(Clone, Copy)]
pub(super) struct Scope {
    /// The array of the variables by name, which keeps what the text alone set from one call to the next.
    held: mir::Local,
    /// Where the array is handed to the text, and the text leaves the next one.
    slot: mir::Local,
}

/// Whether the code holds `eval`, `include` or `require`.
pub(super) fn runs_text(node: Node<'_, '_>) -> bool {
    let mut found = matches!(
        node,
        Node::Construct(
            Construct::Eval(_)
                | Construct::Include(_)
                | Construct::IncludeOnce(_)
                | Construct::Require(_)
                | Construct::RequireOnce(_)
        )
    );
    visit_code(node, &mut |child| found = found || runs_text(child));

    found
}

pub(super) fn variables(node: Node<'_, '_>, found: &mut Vec<Vec<u8>>) {
    if let Node::DirectVariable(variable) = node
        && variable.name != b"$this"
        && !found.iter().any(|name| name == variable.name)
    {
        found.push(variable.name.to_vec());
    }
    node.visit_children(&mut |child| variables(child, found));
}

/// The key a variable has in the scope's array, which is its name with no `$`.
fn key(name: &[u8]) -> mir::Expression {
    let name = name.strip_prefix(b"$").unwrap_or(name);

    boxed(Type::Text, mir::Expression::Text(name.to_vec()))
}

/// The variables of the scope, in the order of their locals.
fn held_variables(body: &Body) -> Vec<(mir::Local, Vec<u8>)> {
    let named = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this");
    let mut variables: Vec<_> = named.map(|(name, local)| (*local, name.clone())).collect();
    variables.sort_unstable_by_key(|(local, _)| local.0);

    variables
}

/// Gives each variable of a method that runs text a local of any type, which the parameters are copied into.
pub(super) fn open(body: &mut Body, method: Node<'_, '_>, statements: &mut Vec<mir::Statement>) {
    let mut names = Vec::new();
    variables(method, &mut names);
    for name in names {
        let parameter = body.names.get(&name).copied();
        let local = body.temporary((Type::Mixed, None));
        if let Some(parameter) = parameter
            && let Some(kind) = body.locals.get(parameter.0).copied()
        {
            let value = mir::Expression::Local(parameter);
            let value = if kind == Type::Mixed { value } else { boxed(kind, value) };
            statements.push(mir::Statement::Set(local, value));
        }
        body.names.insert(name, local);
    }
    let held = body.temporary((Type::Array, None));
    let slot = body.temporary((Type::Mixed, None));
    statements.push(mir::Statement::Set(held, mir::Expression::ArrayOf(Vec::new())));
    body.scope = Some(Scope { held, slot });
}

/// The `static` variables of the method, each held in a shared place, in the order of their holders.
fn held_statics(body: &Body) -> Vec<(mir::Local, Vec<u8>)> {
    let mut statics: Vec<_> = body.shared.iter().map(|(name, holder)| (*holder, name.clone())).collect();
    statics.sort_unstable_by_key(|(holder, _)| holder.0);

    statics
}

/// Puts each variable that is set in the scope's array. A variable that not every path here has set holds null where
/// none set it, so its null goes in only where the array has the name already.
fn fill(body: &Body, scope: Scope) -> Vec<mir::Statement> {
    let entry = |(local, name): (mir::Local, Vec<u8>)| {
        let value = mir::Expression::Local(local);
        if body.set.contains(&name) {
            return mir::Statement::ArraySet(mir::Place::Local(scope.held), key(&name), value);
        }
        let bare = mir::Expression::Text(name.strip_prefix(b"$").unwrap_or(&name).to_vec());
        let held = vec![mir::Expression::Local(scope.held), bare, value];

        mir::Statement::Set(scope.held, mir::Expression::Given("sharp_scope_put", Type::Array, held))
    };

    let shared = |(holder, name): (mir::Local, Vec<u8>)| {
        let value = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);

        mir::Statement::ArraySet(mir::Place::Local(scope.held), key(&name), value)
    };
    let statics = held_statics(body).into_iter().filter(|(_, name)| body.set.contains(name)).map(shared);

    held_variables(body).into_iter().map(entry).chain(statics).collect()
}

/// Reads each variable back from the scope's array, where a name that is not there is unset.
fn read_back(body: &Body, scope: Scope) -> Vec<mir::Statement> {
    let entry = |(local, name): (mir::Local, Vec<u8>)| {
        let held = Box::new(mir::Expression::Local(scope.held));

        mir::Statement::Set(local, mir::Expression::ArrayGet(held, Box::new(key(&name))))
    };

    let shared = |(holder, name): (mir::Local, Vec<u8>)| {
        let held = Box::new(mir::Expression::Local(scope.held));
        let value = mir::Expression::ArrayGet(held, Box::new(key(&name)));
        let given = vec![mir::Expression::Local(holder), value];

        mir::Statement::Evaluate(mir::Expression::Runtime("sharp_shared_set", Type::Bool, given))
    };
    let statics = held_statics(body).into_iter().filter(|(_, name)| body.set.contains(name)).map(shared);

    held_variables(body).into_iter().map(entry).chain(statics).collect()
}

/// After text ran, no variable is known to be set.
fn forget(body: &mut Body) {
    for (_, name) in held_variables(body) {
        body.set.remove(&name);
    }
}

impl Front<'_> {
    /// The object of the class's static properties, as an access reads it.
    pub(super) fn statics(&mut self, class: usize, id: mir::ClassId) -> mir::Expression {
        if self.used[id.0].first_values.is_empty() {
            return mir::Expression::Statics(id);
        }

        mir::Expression::Call(self.function_of(class, STATICS), Vec::new())
    }

    /// The function `STATICS` names.
    pub(super) fn statics_start(&mut self, class: usize) -> Result<mir::Function, Unsupported> {
        let id = self.use_statics(class)?;
        let mut properties = self.used[id.0].properties.iter();
        let started = properties.position(|held| held.name.is_empty() && held.kind.0 == Type::Bool);
        let Some(started) = started else {
            return Err(self.unsupported("Statics with no first value"));
        };
        let object = || Box::new(mir::Expression::Statics(id));
        let set =
            |index, value| mir::Statement::Evaluate(mir::Expression::SetField(object(), id, index, Box::new(value)));
        // Set before the values, so a value that reads another of them finds the object.
        let mut first = vec![set(started, mir::Expression::Bool(true))];
        first.extend(self.used[id.0].first_values.iter().map(|(index, value)| set(*index, value.clone())));
        let body = vec![
            mir::Statement::If {
                condition: mir::Expression::Field(object(), id, started),
                then: Vec::new(),
                otherwise: first,
            },
            mir::Statement::Return(Some(mir::Expression::Statics(id))),
        ];

        Ok(self.written(class, STATICS, 0, Body::default(), Some((Type::Object, None)), body))
    }

    /// The function `STATIC_PROPERTY` starts the name of: the read of a static property, or its write.
    pub(super) fn static_property_function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let written = name.strip_prefix(STATIC_PROPERTY).unwrap_or(name);
        let (property, set) = written.strip_suffix(b"=").map_or((written, false), |property| (property, true));
        let id = self.use_statics(class)?;
        let Some(index) = self.used[id.0].properties.iter().position(|held| held.name == property) else {
            return Err(self.unsupported("A static property the class does not declare"));
        };
        let field = Rc::clone(&self.used[id.0].properties[index]);
        let object = self.statics(class, id);
        if !set {
            let at = self.members_of(class).into_iter().find_map(|(_, member)| match member {
                ClassLikeMember::Property(Property::Plain(held)) if held.modifiers.iter().any(Modifier::is_static) => {
                    Some(held)
                }
                _ => None,
            });
            let Some(at) = at else {
                return Err(self.unsupported("A static property the class does not declare"));
            };
            let mut body = Body::default();
            let read = self.field_read(&mut body, object, (id, index), &field, at)?;
            let statements = vec![mir::Statement::Return(Some(read))];

            return Ok(self.written(class, name, 0, body, Some(field.kind), statements));
        }
        let mut body = Body::default();
        let given = mir::Expression::Local(body.temporary(field.kind));
        let write = self.property_written(object, id, index, &field, given);

        Ok(self.written(class, name, 1, body, None, vec![write]))
    }

    /// A call of the runtime that runs text, with what it runs first, then the scope, `$this`, the class the code is
    /// written in, and the class `static` names, which is `$this`'s where it is empty.
    pub(super) fn in_scope(
        &self,
        body: &mut Body,
        node: &Expression<'_>,
        symbol: &'static str,
        mut arguments: Vec<mir::Expression>,
    ) -> Result<mir::Expression, Unsupported> {
        let Some(scope) = body.scope else {
            return self.refuse(node, "Code that runs text outside a method");
        };
        // The text gets `$this`, and could read a property that has no value yet.
        if !body.unset.is_empty() {
            return self.refuse(node, "A text run before every property is set");
        }
        let this = body.names.get(b"$this".as_slice()).copied();
        let mut before = fill(body, scope);
        let held = mir::Expression::Local(scope.held);
        before.push(mir::Statement::Set(scope.slot, boxed(Type::Array, held)));

        let class = self.classes[self.class].full.to_vec();
        let called = match this {
            Some(_) if self.extended(self.class) => Vec::new(),
            Some(_) => class.clone(),
            None => self.classes[self.bound].full.to_vec(),
        };
        arguments.push(mir::Expression::Address(scope.slot));
        arguments.push(match this {
            Some(this) => boxed(Type::Object, mir::Expression::Local(this)),
            None => mir::Expression::Null(Type::Mixed),
        });
        arguments.push(mir::Expression::Text(class));
        arguments.push(mir::Expression::Text(called));

        let left = mir::Expression::Checked(
            ARRAY,
            Box::new(mir::Expression::Local(scope.slot)),
            super::UNTOLD.to_vec(),
            Vec::new(),
        );
        let mut after = vec![mir::Statement::Set(scope.held, mir::Expression::Cast(Type::Array, Box::new(left)))];
        after.extend(read_back(body, scope));
        forget(body);
        let call = mir::Expression::Given(symbol, Type::Mixed, arguments);

        Ok(mir::Expression::Around(before, Box::new(call), after))
    }

    /// PHP's `extract` in a method that runs text, which writes the names no code here has into the scope too.
    pub(super) fn extract(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        arguments: &[&Expression<'_>],
        scope: Scope,
    ) -> Result<Value, Unsupported> {
        let (data, kept) = match arguments {
            [data] => (data, false),
            [data, Expression::ConstantAccess(flag)] if flag.name.value().ends_with(b"EXTR_OVERWRITE") => (data, false),
            [data, Expression::ConstantAccess(flag)] if flag.name.value().ends_with(b"EXTR_SKIP") => (data, true),
            _ => return self.refuse(node, "An `extract` with these flags"),
        };
        let data = self.value_of(body, data, Type::Array)?;
        let given = body.temporary((Type::Array, None));
        let mut before = fill(body, scope);
        before.push(mir::Statement::Set(given, data));
        // Only a name a variable can have is written, and with `EXTR_SKIP` only one that is not set.
        let filtered =
            vec![mir::Expression::Local(given), mir::Expression::Local(scope.held), mir::Expression::Bool(kept)];
        let written = mir::Expression::Given("sharp_extracted", Type::Array, filtered);
        before.push(mir::Statement::Set(given, written));
        let held = boxed(Type::Array, mir::Expression::Local(scope.held));
        let new = boxed(Type::Array, mir::Expression::Local(given));
        let merged = vec![mir::Expression::ArrayOf(vec![mir::Item::Next(held), mir::Item::Next(new)])];
        before.push(mir::Statement::Set(scope.held, mir::Expression::Given("sharp_array_merge", Type::Array, merged)));
        let count = mir::Expression::ArrayCount(Box::new(mir::Expression::Local(given)));

        let after = read_back(body, scope);
        forget(body);

        Ok((mir::Expression::Around(before, Box::new(count), after), Type::Int))
    }
}
