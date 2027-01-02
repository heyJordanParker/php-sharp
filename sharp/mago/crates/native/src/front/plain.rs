//! A `new`, a call and a static call of a class plain PHP declares, which the PHP compiler writes and the program
//! finds by its name, as a `.sharp` program declares it with an `extern` line (spec section 29).

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_names::binding::Binding;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::PropertyAccess;
use mago_word::word;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::READS;
use super::Runs;
use super::Signature;
use super::Tables;
use super::Unsupported;
use super::WEAK_MAP;
use super::Written;
use super::any::any_shape;
use super::setter;
use super::table_answer;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Type;
use crate::php::classes::is_runtime_class;

/// Whether sharp/runtime writes the class. A `WeakMap` has functions of its own.
fn is_written_by_the_runtime(class: &[u8]) -> bool {
    is_runtime_class(class) && !class.eq_ignore_ascii_case(WEAK_MAP)
}

impl<'program> Front<'program, '_> {
    /// Whether no PHP# file declares the class, so the program makes it and calls it by name: plain PHP of a package,
    /// which the checker reads from the package's source, or a class sharp/runtime writes.
    pub(super) fn is_plain(&self, body: &Body<'_>, class: &[u8]) -> bool {
        if body.tables.templates.contains_key(class) {
            return false;
        }
        let key = self.codebase.class_key(word(class));
        // The checker reads no source of a class the runtime writes.
        is_written_by_the_runtime(class)
            || self
                .codebase
                .get_class_like(key)
                .is_some_and(|found| !found.flags.is_sharp() && !found.flags.is_built_in())
    }

    /// The classes of plain PHP that the program makes, and the methods of each it calls, which a method named
    /// `new` stands for where it only makes one. The build compiles these, and none sharp/runtime writes.
    pub(super) fn plain_called(&self, class: &[u8], method: &[u8]) {
        if !is_written_by_the_runtime(class) {
            self.plain.borrow_mut().insert((class.to_vec(), method.to_vec()));
        }
    }

    /// The values a call by name passes: each argument as one of any type.
    fn plain_arguments(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        arguments: &ArgumentList<'program>,
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let mut values = Vec::new();
        for argument in &arguments.arguments {
            let Argument::Positional(argument) = argument else {
                return self.refuse(expression, "A named argument to a class of plain PHP");
            };
            if argument.ellipsis.is_some() {
                return self.refuse(expression, "A spread argument to a class of plain PHP");
            }
            values.push(self.expression_as(body, argument.value, Some(Type::Mixed))?);
        }

        Ok(values)
    }

    /// Whether the expression is a call that plain PHP answers, whose type the checker may state in a way the program
    /// does not read, so the answer is a value of any type.
    pub(super) fn is_plain_call(&self, body: &Body<'_>, expression: &Expression<'_>) -> bool {
        let object = match expression.unparenthesized() {
            Expression::Call(Call::Method(call)) => {
                if let Expression::ConstantAccess(held) = call.object
                    && matches!(self.checked.names().binding(&held.name), Some(Binding::Class))
                {
                    return self.is_plain(body, &self.checked.names().get(&held.name).to_ascii_lowercase());
                }

                call.object
            }
            Expression::Call(Call::StaticMethod(call)) => {
                return matches!(call.class, Expression::ConstantAccess(held)
                    if matches!(self.checked.names().binding(&held.name), Some(Binding::Class))
                        && self.is_plain(body, &self.checked.names().get(&held.name).to_ascii_lowercase()));
            }
            _ => return false,
        };

        self.class_of(body, object).is_some_and(|instance| {
            body.tables.plain_base(&instance.class).is_some() || self.is_plain(body, &instance.class)
        })
    }

    /// The read of a property that only the plain PHP class above the object's class declares, or none.
    pub(super) fn plain_property(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        access: &PropertyAccess<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let Some(instance) = self.class_of(body, access.object) else {
            // A class named alone is no value, so the checker gives it no type.
            if self.named_class(body, access.object).is_some() {
                return Ok(None);
            }
            // Each class of a union declares the property, so it is read by its name from whichever the value is.
            let types = &self.checked.types().expression_type(access.object).types;
            let classes = types.iter().all(|atomic| matches!(atomic, TAtomic::Object(TObject::Named(_))));
            if types.len() < 2 || !classes {
                return Ok(None);
            }

            return Ok(Some(self.looked(body, expression, access.object, name.value, b"")?));
        };
        if let Some((get, ..)) = self.accessor(body.tables, &instance, &[name.value, READS].concat()) {
            let object = self.expression(body, access.object)?;

            return Ok(Some(get.call(vec![object])));
        }
        let held = self.info(body.tables, &instance);
        let plain = self.is_plain(body, &instance.class);
        if plain && let Some(value) = self.plain_method_value(body, expression, access, &instance)? {
            return Ok(Some(value));
        }
        if !plain
            && (held.is_none_or(|class| class.fields.contains_key(name.value))
                || body.tables.plain_base(&instance.class).is_none())
        {
            return Ok(None);
        }
        Ok(Some(self.looked(body, expression, access.object, name.value, &instance.class)?))
    }

    /// The read of the property `name` of the object by its name, as code of the class `from` reads it.
    fn looked(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        object: &'program Expression<'program>,
        name: &[u8],
        from: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let object = self.expression(body, object)?;
        let key = mir::Expression::Boxed(Type::Text, Box::new(mir::Expression::Text(name.to_vec())));
        let from = mir::Expression::Text(from.to_vec());
        let passed =
            vec![mir::Expression::Boxed(Type::Object, Box::new(object)), mir::Expression::Bool(true), key, from];

        let read = mir::Expression::Runtime("sharp_look_step", Type::Mixed, passed);
        let found = self.checked.types().expression_type(expression);
        if let Some(Concrete::Object(_) | Concrete::Value(Type::Object)) = self.concrete(found, body.arguments) {
            return Ok(mir::Expression::Unboxed(Type::Object, Box::new(read)));
        }
        let (kind, answer) = self.table_kind(body, expression);

        Ok(table_answer(body, name, read, kind, answer))
    }

    /// A method of a plain class's object read as a function value, which calls the method on that object.
    fn plain_method_value(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        access: &PropertyAccess<'program>,
        instance: &Instance,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let found = self.checked.types().expression_type(expression);
        if !matches!(self.concrete(found, body.arguments), Some(Concrete::Function(..))) {
            return Ok(None);
        }
        let kind = self.type_of(body, expression)?;
        let Some((taken, returns)) = super::function_of(kind) else {
            return Ok(None);
        };
        self.plain_called(&instance.class, name.value);
        let number = body.tables.number_function();
        let class = body.tables.add_class(b"lambda", vec![Type::Object], Some(number));
        let receiver = mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class, 0);
        let mut values =
            vec![mir::Expression::Text(instance.class.clone()), mir::Expression::Text(name.value.to_vec()), receiver];
        for (at, held) in taken.iter().enumerate() {
            let local = mir::Expression::Local(mir::Local(at + 1));
            values.push(if *held == Type::Mixed { local } else { mir::Expression::Boxed(*held, Box::new(local)) });
        }
        let called = mir::Expression::Runtime("plain call", Type::Mixed, values);
        let statement = match returns {
            None => mir::Statement::Evaluate(called),
            Some(Type::Mixed) => mir::Statement::Return(Some(called)),
            Some(given) => mir::Statement::Return(Some(mir::Expression::Unboxed(given, Box::new(called)))),
        };
        let mut locals = vec![kind];
        locals.extend(taken);
        body.tables.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters: locals.len(),
                locals,
                returns,
                asynchronous: false,
                yields: None,
                body: vec![statement],
            },
        );
        let object = self.expression(body, access.object)?;
        let values = vec![(0, object)];

        Ok(Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values)))
    }

    /// What an `extern` property's `get` or `set` runs: a read or a write of the key by name, which the class above
    /// answers for with its `__get` and `__set`.
    pub(super) fn extern_body(
        &self,
        body: &mut Body<'_>,
        instance: &Instance,
        signature: &Signature,
        method: &Runs<'_>,
        key: &[u8],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some((this, _)) = body.this.clone() else {
            return self.refuse(&method.name_span, "An `extern` property of no object");
        };
        let object = mir::Expression::Boxed(Type::Object, Box::new(mir::Expression::Local(this)));
        let name = mir::Expression::Text(key.to_vec());
        let from = mir::Expression::Text(instance.class.clone());
        let declared = |named: &[u8]| {
            let template = body.tables.templates.get(&instance.class)?;
            template.methods.iter().find(|held| held.name == named)
        };
        if method.suffix == super::SETS {
            let Some(written) = declared(&setter(method.name)).and_then(|held| held.parameters.first().cloned()) else {
                return self.refuse(&method.name_span, "An `extern` property with no `set`");
            };
            let Some((value, _)) = body.read(b"value") else {
                return self.refuse(&method.name_span, "This `set`");
            };
            let kind = signature.parameters.last().copied().unwrap_or(Type::Mixed);
            let Some(value) = collected(&written, kind, body.arguments, value) else {
                return self.refuse(&method.name_span, "An `extern` property of this type");
            };
            let write = mir::Expression::Runtime("sharp_property_write", Type::Mixed, vec![object, name, value, from]);

            return Ok(vec![mir::Statement::Evaluate(write)]);
        }
        let Some(written) = declared(&[method.name, READS].concat()).and_then(|held| held.returns.clone()) else {
            return self.refuse(&method.name_span, "An `extern` property with no type");
        };
        let read = mir::Expression::Runtime(
            "sharp_look_step",
            Type::Mixed,
            vec![object, mir::Expression::Bool(true), mir::Expression::Boxed(Type::Text, Box::new(name)), from],
        );
        let Some(found) = written.with(body.arguments) else {
            return self.refuse(&method.name_span, "An `extern` property of this type");
        };
        let value = match &found {
            Concrete::Object(_) => self.extern_object(body, instance, method.name, &found, read, false)?,
            Concrete::Nullable(held) if matches!(**held, Concrete::Object(_)) => {
                self.extern_object(body, instance, method.name, held, read, true)?
            }
            _ => {
                let (kind, answer) = Self::answer_of(&found);

                table_answer(body, method.name, read, kind, answer)
            }
        };

        Ok(vec![mir::Statement::Return(Some(value))])
    }

    /// The object a read gave, null where the property may be null, and else a `TypeError`.
    fn extern_object(
        &self,
        body: &mut Body<'_>,
        owner: &Instance,
        name: &[u8],
        found: &Concrete,
        read: mir::Expression,
        nullable: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let held = body.temporary(Type::Mixed);
        let value = || Box::new(mir::Expression::Local(held));
        let templates = &body.tables.templates;
        let interfaces = &body.tables.interfaces;
        let shown = |kind: &Concrete| {
            let text = type_text(templates, interfaces, kind).unwrap_or_default();

            text.into_iter().map(|byte| if byte == b'\\' { b'.' } else { byte }).collect::<Vec<u8>>()
        };
        let prefix =
            [&*shown(&Concrete::Object(owner.clone())), b".", name, b": Return value must be of type "].concat();
        let wanted = [&*prefix, &*shown(found)].concat();
        let thrown = |tail: &[u8]| {
            let message = Box::new(mir::Expression::Text([&*wanted, tail].concat()));
            let error = mir::Expression::Exception(mir::Exception::Type, message);

            mir::Expression::Throw(Box::new(error), Type::Object)
        };
        let otherwise = if nullable {
            mir::Expression::Null(Type::Object)
        } else {
            mir::Expression::Conditional(
                Box::new(mir::Expression::IsNull(value())),
                Box::new(thrown(b", null returned")),
                Box::new(thrown(b", another type returned")),
            )
        };
        let test = mir::Expression::IsKind(Type::Object, value());
        let object = mir::Expression::Unboxed(Type::Object, value());
        let chosen = mir::Expression::Conditional(Box::new(test), Box::new(object), Box::new(otherwise));

        Ok(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(read))), Box::new(chosen)))
    }

    /// The local that holds a copy of the `extern` property `access` names, read before the statement that changes it
    /// in place and written back after it, or none for any other property.
    pub(super) fn extern_copy(
        &self,
        body: &mut Body<'_>,
        access: &PropertyAccess<'program>,
    ) -> Result<Option<mir::Local>, Unsupported> {
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let Some(instance) = self.class_of(body, access.object) else {
            return Ok(None);
        };
        let Some((get, _, Some(kind))) = self.accessor(body.tables, &instance, &[name.value, READS].concat()) else {
            return Ok(None);
        };
        let Some((set, ..)) = self.accessor(body.tables, &instance, &setter(name.value)) else {
            return self.refuse(access.object, "A change in place of an `extern` property with no `set`");
        };
        let (held, copy) = (body.temporary(Type::Object), body.temporary(kind));
        let object = self.expression(body, access.object)?;
        let local = |local: mir::Local| mir::Expression::Local(local);
        let before = mir::Statement::Set(
            copy,
            mir::Expression::Then(
                Box::new(mir::Expression::Assign(held, Box::new(object))),
                Box::new(get.call(vec![local(held)])),
            ),
        );
        let after = mir::Statement::Evaluate(set.call(vec![local(held), local(copy)]));
        body.copies.push((before, after));

        Ok(Some(copy))
    }

    /// `new` of a class plain PHP declares, or none when the program declares it.
    pub(super) fn plain_new(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        instantiation: &Instantiation<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some(instance) = self.class_of(body, expression) else {
            return Ok(None);
        };
        if !self.is_plain(body, &instance.class) {
            return Ok(None);
        }
        let mut values = vec![mir::Expression::Text(instance.class.clone())];
        if let Some(arguments) = &instantiation.argument_list {
            values.extend(self.plain_arguments(body, expression, arguments)?);
        }
        self.plain_called(&instance.class, b"");
        let made = mir::Expression::Runtime("sharp_new", Type::Mixed, values);

        Ok(Some(mir::Expression::Unboxed(Type::Object, Box::new(made))))
    }

    /// The text a plain class's object shows as, which its `toString` gives.
    pub(super) fn plain_text(&self, class: &[u8], object: mir::Expression) -> mir::Expression {
        self.plain_called(class, b"toString");
        let values = vec![mir::Expression::Text(class.to_vec()), mir::Expression::Text(b"toString".to_vec()), object];
        let called = mir::Expression::Runtime("plain call", Type::Mixed, values);

        mir::Expression::Unboxed(Type::Text, Box::new(called))
    }

    /// The call of `name` on the object, or on the class `object` names, when plain PHP declares the class.
    pub(super) fn plain_call(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        object: Option<&Expression<'program>>,
        receiver: Option<mir::Expression>,
        name: &[u8],
        arguments: &ArgumentList<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some(object) = object else {
            return Ok(None);
        };
        let named = match object.unparenthesized() {
            Expression::ConstantAccess(held)
                if matches!(self.checked.names().binding(&held.name), Some(Binding::Class)) =>
            {
                Some(self.checked.names().get(&held.name).to_ascii_lowercase())
            }
            _ => None,
        };
        let class = match &named {
            Some(class) => class.clone(),
            None => match self.class_of(body, object) {
                Some(instance) => instance.class,
                None => return Ok(None),
            },
        };
        let below = body.tables.plain_base(&class).is_some();
        if !below && !self.is_plain(body, &class) {
            return Ok(None);
        }
        let mut values = Vec::new();
        let called = if below {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            let child = stub_name(&class);
            self.plain.borrow_mut().insert((child.clone(), name.to_vec()));
            values.extend([mir::Expression::Text(child), mir::Expression::Text(name.to_vec()), held]);
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Runtime("link call", Type::Mixed, values)
        } else if named.is_some() {
            values.push(mir::Expression::Text(class.clone()));
            values.push(mir::Expression::Text(name.to_vec()));
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Runtime("sharp_call_static", Type::Mixed, values)
        } else if is_written_by_the_runtime(&class) {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            values.push(mir::Expression::Boxed(Type::Object, Box::new(held)));
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Named(Box::new(mir::Expression::Text(name.to_vec())), values)
        } else {
            let held = match receiver {
                Some(receiver) => receiver,
                None => self.expression(body, object)?,
            };
            values.extend([mir::Expression::Text(class.clone()), mir::Expression::Text(name.to_vec()), held]);
            values.extend(self.plain_arguments(body, expression, arguments)?);

            mir::Expression::Runtime("plain call", Type::Mixed, values)
        };
        if below_is_none(&called) {
            self.plain_called(&class, name);
        }
        let found = self.checked.types().expression_type(expression);
        if let Some(Concrete::Object(_) | Concrete::Value(Type::Object)) = self.concrete(found, body.arguments) {
            return Ok(Some(mir::Expression::Unboxed(Type::Object, Box::new(called))));
        }
        let (kind, answer) = self.table_kind(body, expression);

        Ok(Some(table_answer(body, name, called, kind, answer)))
    }
}

/// Whether the call is the one of the runtime's names, not one the link joins.
fn below_is_none(called: &mir::Expression) -> bool {
    !matches!(called, mir::Expression::Runtime("link call", ..))
}

/// The name the PHP compiler knows a class of the program by, where it is declared to it as an empty subclass of the
/// plain PHP class it extends: lowercase, with the namespace's backslashes.
#[must_use]
pub fn stub_name(class: &[u8]) -> Vec<u8> {
    class.iter().map(|byte| if *byte == b'.' { b'\\' } else { byte.to_ascii_lowercase() }).collect()
}

/// The type arguments a generic class or method gets where plain PHP makes or calls it by name, which are its bounds
/// (spec section 11).
pub(super) fn raw_bounds(bounds: &[Option<Written>]) -> Option<Vec<Concrete>> {
    bounds
        .iter()
        .map(|bound| match bound {
            Some(written) => written.with(&[]),
            None => Some(Concrete::Value(Type::Mixed)),
        })
        .collect()
}

fn raw_arguments(template: &Declared) -> Option<Vec<Concrete>> {
    if template.type_parameters.is_empty() || template.is_abstract {
        return None;
    }

    raw_bounds(&template.bounds)
}

/// Each generic class of `declared` that plain PHP makes by one of `names`, with its bounds as type arguments, and
/// each generic method of such a class, that `Tables::new` is told to compile.
#[must_use]
pub fn plain_raw(declared: &[Declared], names: &[Vec<u8>]) -> Vec<super::Specialization> {
    let mut found = Vec::new();
    for template in declared.iter().filter(|template| names.contains(&stub_name(&template.key))) {
        let arguments = if template.type_parameters.is_empty() { Some(Vec::new()) } else { raw_arguments(template) };
        let Some(arguments) = arguments else {
            continue;
        };
        let instance = Instance { class: template.key.clone(), arguments };
        // A class with static members is compiled when plain PHP names it, as a generic one is.
        let statics = !template.statics.is_empty() || template.methods.iter().any(|method| method.is_static);
        if !template.type_parameters.is_empty() || statics {
            found.push(super::Specialization(super::Use::Class(instance.clone())));
        }
        for method in template.methods.iter().filter(|method| !method.type_parameters.is_empty()) {
            if let Some(bounds) = raw_bounds(&method.bounds) {
                let used = super::Use::Method(instance.clone(), method.name.clone(), bounds);
                found.push(super::Specialization(used));
            }
        }
    }

    found
}

/// A class of the program that plain PHP may make by its name.
#[derive(Debug)]
pub struct PlainMade {
    /// The name plain PHP writes it by, as [`stub_name`] writes it.
    pub name: Vec<u8>,
    pub class: mir::ClassId,
    /// The constructor of the class, which `new` of its name runs, with what a call by name may leave out of it.
    pub construct: Option<(mir::FunctionId, Vec<mir::Taken>)>,
    /// Each public instance method plain PHP calls on an object of the class, with what a call by name takes.
    pub methods: Vec<(mir::FunctionId, Vec<mir::Taken>)>,
}

/// What a class of the program that extends a class of plain PHP declares again, as that class's code reaches it.
#[derive(Debug)]
pub struct PlainChild {
    /// The name its stub goes by, as [`stub_name`] writes it.
    pub name: Vec<u8>,
    pub class: mir::ClassId,
    /// The constructor of the class, which `new` of its name runs, with what a call by name may leave out of it.
    pub construct: Option<(mir::FunctionId, Vec<mir::Taken>)>,
    pub parent: Vec<u8>,
    /// Each method that takes the place of one of the class above, by its lowercase name, with the function the
    /// plain PHP's code runs for it.
    pub methods: Vec<(Vec<u8>, mir::FunctionId)>,
    /// Each property that takes the place of one of the class above, by the place of its field, with the functions
    /// that read it and write it as the plain PHP's code holds it.
    pub properties: Vec<(usize, mir::FunctionId, mir::FunctionId)>,
}

/// A PHP# interface a class of plain PHP may implement, with the place of each of its methods in a class's table.
#[derive(Debug)]
pub struct PlainInterface {
    /// The name the PHP compiler knows the interface by, as [`stub_name`] writes it.
    pub name: Vec<u8>,
    /// Each method, by its lowercase name.
    pub methods: Vec<PlainMember>,
}

/// A method of a PHP# interface, which a plain class runs where a program calls it through the interface.
#[derive(Debug)]
pub struct PlainMember {
    /// The lowercase name.
    pub name: Vec<u8>,
    /// The method's column in a class's table.
    pub column: usize,
    /// What it takes after its object.
    pub parameters: Vec<Type>,
    pub returns: Option<Type>,
    /// What the `TypeError` says of a result that is not of the type the member states, with a zero byte where the type
    /// given goes. None where the result is not checked.
    pub told: Option<Vec<u8>>,
}

/// The class of plain PHP that the class `key` extends, through the classes of the program above it.
fn plain_root<'declared>(declared: &'declared [Declared], key: &[u8]) -> Option<&'declared [u8]> {
    let mut key = key;
    for _ in 0..declared.len() {
        let found = declared.iter().find(|class| class.key == key)?;
        let base = found.implements.iter().map(|(base, _)| base.as_slice()).find(|base| {
            !base.eq_ignore_ascii_case(super::DISPOSABLE)
                && !base.eq_ignore_ascii_case(super::EQUATABLE)
                && !base.eq_ignore_ascii_case(super::JSON_SERIALIZABLE)
        })?;
        if declared.iter().any(|class| class.key == base) {
            key = base;
            continue;
        }

        return Some(base);
    }

    None
}

/// What the classes of the program declare again of the classes of plain PHP they extend.
#[must_use]
pub fn plain_outside(declared: &[Declared]) -> crate::php::Outside {
    let mut outside = crate::php::Outside {
        classes: declared.iter().map(|class| stub_name(&class.key)).collect(),
        ..Default::default()
    };
    for class in declared {
        let Some(parent) = plain_root(declared, &class.key) else {
            continue;
        };
        for method in &class.methods {
            if method.is_virtual && !method.is_static && !method.is_abstract && method.name != CONSTRUCTOR {
                outside.methods.push((parent.to_vec(), method.name.to_ascii_lowercase()));
            }
        }
        for property in &class.override_properties {
            outside.properties.push((parent.to_vec(), property.clone()));
        }
    }

    outside
}

impl Tables {
    /// The constructor of the class and what it takes of a call by name, which says what each last parameter has when
    /// the call leaves it out.
    fn constructor_taken(
        &self,
        instance: &Instance,
        template: &Declared,
        checked: bool,
    ) -> Option<(mir::FunctionId, Vec<mir::Taken>)> {
        let method = template.methods.iter().find(|method| method.name == CONSTRUCTOR)?;

        self.method_taken(instance, template, method, checked)
    }

    /// Each public method of the class that a call by name reaches, with what it takes. A generic method is the
    /// one compiled for its bounds.
    fn methods_taken(&self, instance: &Instance, template: &Declared) -> Vec<(mir::FunctionId, Vec<mir::Taken>)> {
        let reached = |method: &&super::DeclaredMethod| method.name != CONSTRUCTOR && !method.is_abstract;
        let reached_own = |method: &&super::DeclaredMethod| !method.computed && !method.variadic;
        let mut found: Vec<_> = template
            .methods
            .iter()
            .filter(reached)
            .filter(reached_own)
            .filter_map(|method| self.method_taken(instance, template, method, true))
            .collect();
        // A method of a class above that reads `Self` has a copy for this class.
        let mut above = template.base.as_ref().and_then(|base| self.templates.get(base));
        while let Some(class) = above {
            for method in class.methods.iter().filter(|method| class.late_clones.contains(&method.name)) {
                if template.methods.iter().any(|own| own.name == method.name) {
                    continue;
                }
                found.extend(self.method_taken(instance, template, method, true));
            }
            above = class.base.as_ref().and_then(|base| self.templates.get(base));
        }

        found
    }

    /// The method and what it takes of a call by name, which says what each last parameter has when the call leaves
    /// it out, which classes an object parameter accepts, and what reads a collection parameter.
    fn method_taken(
        &self,
        instance: &Instance,
        template: &Declared,
        method: &super::DeclaredMethod,
        checked: bool,
    ) -> Option<(mir::FunctionId, Vec<mir::Taken>)> {
        let types = if method.type_parameters.is_empty() { Vec::new() } else { raw_bounds(&method.bounds)? };
        let signature = self.signatures.get(&(instance.clone(), method.name.clone(), types))?;
        if signature.by_ref.is_some() {
            return None;
        }
        let first = signature.parameters.len().saturating_sub(method.optional.len());
        let arguments = &signature.arguments;
        let mut taken = Vec::new();
        for (at, kind) in signature.parameters.iter().enumerate() {
            // A variadic parameter gathers what the call gives from its place on, and none as an empty `List`.
            let gathers = method.variadic && at + 1 == signature.parameters.len();
            let default = match at.checked_sub(first) {
                _ if gathers => match kind {
                    Type::List(element) => Some(mir::Expression::List(*element, Vec::new())),
                    _ => return None,
                },
                Some(place) => Some(signature.optional.get(place)?.value(*kind, &self.classes)?),
                None => None,
            };
            let spread = if gathers { "..." } else { "" };
            // Plain PHP names an argument by the parameter's own name.
            let written_as = method.named.get(at).filter(|_| method.named.len() == signature.parameters.len());
            let written_as = written_as.map_or_else(|| format!("$arg{at}").into_bytes(), Clone::clone);
            let name = [spread.as_bytes(), written_as.as_slice()].concat();
            let written = method.parameters.get(at)?.with(arguments)?;
            let shown = type_text(&self.templates, &self.interfaces, &written).unwrap_or_default();
            let lossy = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
            let told = format!(
                "{}::{}(): Argument #{} must be of type {}, \0 given",
                lossy(&template.name).replace('.', "\\"),
                lossy(&method.name),
                at + 1,
                lossy(&shown),
            )
            .into_bytes();
            let convert = self.collection_taken(&written, &told);
            let object = self.accepted_by(&written).map(|classes| mir::ClassCheck { classes, name: shown, told });
            let plain = kind.is_maybe()
                || matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text | Type::Mixed | Type::Array);
            if checked && !plain && convert.is_none() && object.is_none() {
                return None;
            }
            taken.push(mir::Taken { name, written: Vec::new(), mask: None, default, object, convert });
        }

        Some((signature.id, taken))
    }

    /// The parameters of a lambda whose class a call by name checks, or none where it takes no object.
    pub(super) fn lambda_taken(
        &self,
        written: &[Concrete],
        parameters: &[(&mago_syntax::cst::FunctionLikeParameter<'_>, Type)],
    ) -> Option<Vec<mir::Taken>> {
        if !parameters.iter().any(|(_, kind)| *kind == Type::Object) {
            return None;
        }
        let mut taken = Vec::new();
        for (at, ((_, kind), written)) in parameters.iter().zip(written).enumerate() {
            let shown = type_text(&self.templates, &self.interfaces, written).unwrap_or_default();
            let object = match kind {
                Type::Object => {
                    let classes = self.accepted_by(written)?;
                    let shown_text = String::from_utf8_lossy(&shown);
                    let told = format!("lambda(): Argument #{} must be of type {shown_text}, \0 given", at + 1);

                    Some(mir::ClassCheck { classes, name: shown, told: told.into_bytes() })
                }
                _ => None,
            };
            let name = format!("$arg{at}").into_bytes();
            taken.push(mir::Taken { name, written: Vec::new(), mask: None, default: None, object, convert: None });
        }

        Some(taken)
    }

    /// The classes of the program an object of the type may be of, or none for a type that is no class.
    pub(super) fn accepted_by(&self, written: &Concrete) -> Option<Vec<mir::ClassId>> {
        match written {
            Concrete::Object(wanted) => Some(self.accepted(wanted)),
            // The classes that are each of the types: every one the first accepts that the others accept too.
            Concrete::Both(wanted) => {
                let mut classes = wanted.iter().map(|each| self.accepted(each));
                let first = classes.next().unwrap_or_default();

                Some(first.into_iter().filter(|id| classes.clone().all(|other| other.contains(id))).collect())
            }
            Concrete::Either(parts) => {
                let mut classes: Vec<mir::ClassId> = Vec::new();
                for part in parts {
                    classes.extend(self.accepted_by(part)?);
                }
                classes.sort_by_key(|id| id.0);
                classes.dedup();

                Some(classes)
            }
            _ => None,
        }
    }

    /// The classes of the program an object of the class `wanted` names may be of, each with the type arguments `wanted`
    /// gives where it is that class.
    fn accepted(&self, wanted: &Instance) -> Vec<mir::ClassId> {
        let interface = self.interfaces.contains_key(&wanted.class);
        let implements = |key: &[u8]| {
            interface
                && super::inheritance::lineage(&self.templates, key).iter().any(|found| {
                    super::closure(&self.interfaces, &found.implements, &[])
                        .iter()
                        .any(|held| held.class == wanted.class)
                })
        };
        let mut found: Vec<mir::ClassId> = self
            .classes
            .iter()
            .filter(|(held, _)| {
                (super::inheritance::is_a(&self.templates, &held.class, &wanted.class) || implements(&held.class))
                    && (held.class != wanted.class || held.arguments == wanted.arguments)
            })
            .map(|(_, info)| info.id)
            .collect();
        found.sort_by_key(|id| id.0);

        found
    }

    /// Each interface of the program with a method a call goes through, with the columns of its methods.
    #[must_use]
    pub fn plain_interfaces(&self) -> Vec<PlainInterface> {
        let mut found: Vec<PlainInterface> = Vec::new();
        for ((instance, method), slot) in &self.slots {
            if !instance.arguments.is_empty() {
                continue;
            }
            let name = stub_name(&instance.class);
            let stated: Option<&[u8]> = match slot.returns {
                Some(Type::Int) => Some(b"int"),
                Some(Type::Float) => Some(b"float"),
                Some(Type::Bool) => Some(b"bool"),
                Some(Type::Text) => Some(b"string"),
                _ => None,
            };
            let written = type_text(&self.templates, &self.interfaces, &Concrete::Object(instance.clone()))
                .unwrap_or_default()
                .into_iter()
                .map(|byte| if byte == b'\\' { b'.' } else { byte })
                .collect::<Vec<u8>>();
            let told = stated.map(|stated| {
                [&*written, b".", method, b"(): Return value must be of type ", stated, b", \0 returned"].concat()
            });
            let held = PlainMember {
                name: method.to_ascii_lowercase(),
                column: slot.index,
                parameters: slot.parameters.clone(),
                returns: slot.returns,
                told,
            };
            match found.iter_mut().find(|interface| interface.name == name) {
                Some(interface) => interface.methods.push(held),
                None => found.push(PlainInterface { name, methods: vec![held] }),
            }
        }
        for interface in &mut found {
            interface.methods.sort_by(|left, right| left.name.cmp(&right.name));
        }
        found.sort_by(|left, right| left.name.cmp(&right.name));

        found
    }

    /// Each class of the program that plain PHP can make by its name.
    #[must_use]
    pub fn plain_made(&self) -> Vec<PlainMade> {
        let mut made = Vec::new();
        for (instance, info) in &self.classes {
            let Some(template) = self.templates.get(&instance.class) else {
                continue;
            };
            let raw = raw_arguments(template).is_some_and(|arguments| arguments == instance.arguments);
            if !(instance.arguments.is_empty() || raw)
                || template.is_abstract
                || self.plain_base(&instance.class).is_some()
            {
                continue;
            }
            made.push(PlainMade {
                name: stub_name(&instance.class),
                class: info.id,
                construct: self.constructor_taken(instance, template, true),
                methods: self.methods_taken(instance, template),
            });
        }
        made.sort_by_key(|held| held.class.0);

        made
    }

    /// Each class of the program that extends a class of plain PHP, with the functions the plain PHP's code runs for
    /// what the class declares again.
    #[must_use]
    pub fn plain_children(&self) -> Vec<PlainChild> {
        let mut children = Vec::new();
        for (instance, info) in &self.classes {
            let (Some(plain), Some(template)) = (self.plain_base(&instance.class), self.templates.get(&instance.class))
            else {
                continue;
            };
            if !instance.arguments.is_empty() {
                continue;
            }
            let methods = template
                .methods
                .iter()
                .filter(|method| method.is_virtual && !method.is_static && !method.is_abstract)
                .filter(|method| method.name != CONSTRUCTOR)
                .filter_map(|method| self.bridge(instance, info, method))
                .collect();
            let properties = template
                .override_properties
                .iter()
                .filter_map(|name| self.accessors(instance, info, template, name))
                .collect();
            children.push(PlainChild {
                name: stub_name(&instance.class),
                class: info.id,
                construct: self.constructor_taken(instance, template, false),
                parent: plain.name.clone(),
                methods,
                properties,
            });
        }
        children.sort_by_key(|child| child.class.0);

        children
    }

    /// The function that runs the method for plain PHP, which passes and takes each value as one of any type.
    fn bridge(
        &self,
        instance: &Instance,
        info: &super::ClassInfo,
        method: &super::DeclaredMethod,
    ) -> Option<(Vec<u8>, mir::FunctionId)> {
        let signature = self.signatures.get(&(instance.clone(), method.name.clone(), Vec::new()))?;
        if signature.by_ref.is_some() || signature.variadic.is_some() || signature.is_static {
            return None;
        }
        let mut locals = vec![Type::Object];
        let mut arguments = vec![mir::Expression::Local(mir::Local(0))];
        for (at, kind) in signature.parameters.iter().enumerate() {
            let held = mir::Expression::Local(mir::Local(at + 1));
            locals.push(Type::Mixed);
            arguments.push(match kind {
                Type::Mixed => held,
                Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object => {
                    mir::Expression::Unboxed(*kind, Box::new(held))
                }
                _ => return None,
            });
        }
        let call = mir::Expression::Call(signature.id, arguments);
        let body = match (&method.returns, signature.returns) {
            (_, None) => {
                vec![mir::Statement::Evaluate(call), mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed)))]
            }
            (Some(written), Some(kind)) => {
                let held = collected(written, kind, &info.arguments, call)?;
                vec![mir::Statement::Return(Some(held))]
            }
            (None, Some(_)) => return None,
        };
        let parameters = locals.len();
        let function = self.written("bridge", parameters, locals, Type::Mixed, body);

        Some((method.name.to_ascii_lowercase(), function))
    }

    /// The functions that read and write the field of the property for plain PHP, with the place of the field.
    fn accessors(
        &self,
        instance: &Instance,
        info: &super::ClassInfo,
        template: &Declared,
        name: &[u8],
    ) -> Option<(usize, mir::FunctionId, mir::FunctionId)> {
        let (at, kind) = *info.fields.get(name)?;
        let (_, written) = template.fields.iter().find(|(field, _)| field == name)?;
        let _ = instance;
        let this = || Box::new(mir::Expression::Local(mir::Local(0)));
        let read = mir::Expression::Field(this(), info.id, at);
        let held = collected(written, kind, &info.arguments, read)?;
        let get =
            self.written("property", 1, vec![Type::Object], Type::Mixed, vec![mir::Statement::Return(Some(held))]);
        let value = mir::Expression::Local(mir::Local(1));
        let set = |stored: mir::Expression| {
            mir::Statement::Evaluate(mir::Expression::SetField(this(), info.id, at, Box::new(stored)))
        };
        let (mut locals, mut body) = (vec![Type::Object, Type::Mixed], Vec::new());
        match kind {
            Type::Mixed => body.push(set(value)),
            Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object => {
                body.push(set(mir::Expression::Unboxed(kind, Box::new(value))));
            }
            Type::List(_) | Type::Table { .. } => {
                let concrete = written.with(&info.arguments)?;
                let shape = any_shape(&concrete)?;
                let (read, problems) = (mir::Local(2), mir::Local(3));
                locals.extend([kind, Type::Table { text: true, values: mir::Element::Counted }]);
                let parsed = mir::Expression::Parsed(shape, Box::new(value), read, problems);
                let then = vec![set(mir::Expression::Local(read))];
                body.push(mir::Statement::If { condition: parsed, then, otherwise: Vec::new() });
            }
            _ => return None,
        }
        body.push(mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed))));
        let put = self.written("property", 2, locals, Type::Mixed, body);

        Some((at, get, put))
    }
}

/// `value`, a `kind` that `written` writes, as one of any type.
fn collected(
    written: &super::Written,
    kind: Type,
    arguments: &[(Vec<u8>, Concrete)],
    value: mir::Expression,
) -> Option<mir::Expression> {
    Some(match kind {
        Type::Mixed => value,
        Type::Int
        | Type::Float
        | Type::Bool
        | Type::Text
        | Type::Object
        | Type::MaybeInt
        | Type::MaybeFloat
        | Type::MaybeBool => mir::Expression::Boxed(kind, Box::new(value)),
        Type::List(_) | Type::Table { .. } => {
            let shape = any_shape(&written.with(arguments)?)?;

            mir::Expression::Collected(shape, Box::new(value))
        }
        _ => return None,
    })
}
