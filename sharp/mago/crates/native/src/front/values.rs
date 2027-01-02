//! `Property.get(receiver)` and `Property.set(receiver, value)`, and a `Field`'s: the read and the write of a member
//! by its name, spec section 25. What they refuse, they say as the engine says it. The standard library's
//! `Internal.readProperty` and `Internal.fill` reach a member whatever its access, as `Sharp.Data` fills an entity.

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Fallback;
use super::Front;
use super::Instance;
use super::STARTED;
use super::Specialization;
use super::Tables;
use super::Unsupported;
use super::Use;
use super::Written;
use super::any::any_shape;
use super::any::shape_of_held;
use super::members::Member;
use super::members::classes;
use super::members::listed;
use super::methods::reaches;
use super::reflect::boxed_default;
use super::reflect::by_text;
use super::setter;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Exception;
use crate::mir::Type;

const READ: &str = "read";
const WRITE: &str = "write";
const HAS_DEFAULT: &str = "has default";
const DEFAULT: &str = "default";
const READ_ANY: &str = "readProperty";
const FILL: &str = "fill";

/// The locals of the two functions: the parameters of `Internal.read`, and the value `Internal.write` adds.
const RECEIVER: mir::Local = mir::Local(0);
const CLASS: mir::Local = mir::Local(1);
const NAME: mir::Local = mir::Local(2);
const VALUE: mir::Local = mir::Local(3);

/// One member a class value's class holds.
struct Reached<'tables> {
    member: &'tables Member,
    /// The class that declares it.
    declaring: Instance,
    /// The name a message gives that class.
    class: Vec<u8>,
}

impl Reached<'_> {
    /// The class that declares it, the name a message gives that class, and the member's own.
    fn named(&self) -> (&Instance, &[u8], &[u8]) {
        (&self.declaring, &self.class, &self.member.name)
    }
}

impl<'program> Front<'program, '_> {
    /// What `Internal.read(receiver, class, name)` gives.
    pub(super) fn value_read(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 3],
        any_access: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let mut values = Vec::new();
        for value in read {
            values.push(self.expression(body, value)?);
        }
        let function = match body.tables.reflection(if any_access { READ_ANY } else { READ }) {
            Some(function) => function,
            None => self.access_function(body.tables, false, any_access, None),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// What `Internal.write(receiver, class, name, value)` does, and `Internal.fill` of the same values.
    pub(super) fn value_written(
        &self,
        body: &mut Body<'_>,
        read: [&Expression<'program>; 4],
        any_access: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let [receiver, class, name, value] = read;
        let mut values = Vec::new();
        for read in [receiver, class, name] {
            values.push(self.expression(body, read)?);
        }
        values.push(self.expression_as(body, value, Some(Type::Mixed))?);
        let function = match body.tables.reflection(if any_access { FILL } else { WRITE }) {
            Some(function) => function,
            None => self.access_function(body.tables, true, any_access, None),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// What `Internal.readField(receiver, class, name)`, or `writeField` with a value, does.
    pub(super) fn field_used(
        &self,
        body: &mut Body<'_>,
        read: &[&Expression<'program>],
    ) -> Result<mir::Expression, Unsupported> {
        let mut values = Vec::new();
        for (position, value) in read.iter().enumerate() {
            let wanted = (position == VALUE.0).then_some(Type::Mixed);
            values.push(self.expression_as(body, value, wanted)?);
        }

        Ok(self.field_call(body.tables, values, None))
    }

    /// `field.get(receiver)` or `field.set(receiver, value)` written in the app, whose class reaches the fields a use of
    /// its own would.
    pub(super) fn field_of_app(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        field: &Expression<'program>,
        read: &[&Expression<'program>],
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let instance = Instance { class: b"sharp\\field".to_vec(), arguments: Vec::new() };
        let refuse = || self.refuse(expression, "This use of a `Field`");
        let (Some(info), Some(caller)) = (self.info(tables, &instance), self.declared_here(tables)) else {
            return refuse();
        };
        let found = [b"declaringClass".as_slice(), b"name"].map(|field| info.fields.get(field).copied());
        let [Some(class), Some(name)] = found else {
            return refuse();
        };
        let held = body.temporary(Type::Object);
        let object = self.expression(body, field)?;
        let part = |index| {
            let held = Box::new(mir::Expression::Local(held));

            mir::Expression::Field(held, info.id, index)
        };
        let [receiver, rest @ ..] = read else {
            return refuse();
        };
        let mut values = vec![self.expression_as(body, receiver, Some(Type::Object))?, part(class.0), part(name.0)];
        for value in rest {
            values.push(self.expression_as(body, value, Some(Type::Mixed))?);
        }
        let used = self.field_call(tables, values, Some(caller));

        let used = mir::Expression::Around(vec![mir::Statement::Set(held, object)], Box::new(used), Vec::new());

        Ok(self.at(expression, used))
    }

    fn field_call(&self, tables: &Tables, values: Vec<mir::Expression>, caller: Option<&[u8]>) -> mir::Expression {
        let writes = values.len() > VALUE.0;
        let member = if writes { "writeField" } else { "readField" };
        let what = format!("{member} {}", String::from_utf8_lossy(caller.unwrap_or_default()));
        let function = match tables.reflection(&what) {
            Some(function) => function,
            None => {
                let function = self.field_function(tables, writes, caller);
                tables.keep_reflection(what, function);

                function
            }
        };

        mir::Expression::Call(function, values)
    }

    fn field_function(&self, tables: &Tables, writes: bool, caller: Option<&[u8]>) -> mir::FunctionId {
        let gives = if writes { Type::Bool } else { Type::Mixed };
        let unread = || {
            let what = if writes { "`set`" } else { "`get`" };

            throws(Exception::Error, format!("{what} of this field is not compiled yet.").into_bytes(), gives)
        };
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some((members, arguments)) = listed(tables, &instance) else {
                continue;
            };
            let found = members.into_iter().filter(|(_, member)| member.stored).map(|(declaring, member)| {
                let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
                let found = class_text(tables, &declaring).and_then(|class| {
                    if let Some(caller) = caller
                        && !reaches(&tables.templates, member.visibility, &declaring.class, caller)
                    {
                        return refused_access(tables, member, &declaring, &class, caller, gives);
                    }
                    let kind = member.written.as_ref()?.with(&arguments)?;
                    let reached = Reached { member, declaring, class };
                    if member.is_static {
                        self.static_used(tables, &reached, &kind, writes)
                    } else if writes {
                        self.member_write(tables, &reached, &kind, false, true)
                    } else {
                        self.member_read(tables, &reached, &kind, false, true)
                    }
                });

                (member.name.clone(), found.unwrap_or_else(unread))
            });
            arms.push((text, by_text(found.collect(), NAME, &unread())));
        }
        let found = by_text(arms, CLASS, &unread());
        let mut locals = vec![Type::Object, Type::Text, Type::Text];
        if writes {
            locals.push(Type::Mixed);
        }
        let body = vec![mir::Statement::Return(Some(found))];

        tables.written(if writes { "writeField" } else { "readField" }, locals.len(), locals, gives, body)
    }

    /// The read or the write of a static `Field`'s storage, which runs no initial value of its class.
    fn static_used(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        writes: bool,
    ) -> Option<mir::Expression> {
        if !is_boxed(tables, kind) {
            return None;
        }
        let info = self.info(tables, &reached.declaring)?;
        let statics = info.statics.as_ref()?;
        let (index, _) = statics.fields.get(&reached.member.name).copied()?;
        let object = || Box::new(mir::Expression::Statics(statics.class));
        let gives = if writes { Type::Bool } else { Type::Mixed };
        let used = if writes {
            let new_value = mir::Expression::Local(VALUE);
            let (holds, value) = self.assigned(tables, kind, &new_value)?;
            let set = mir::Expression::SetField(object(), statics.class, index, Box::new(value));
            let written = mir::Expression::Then(Box::new(set), Box::new(mir::Expression::Bool(true)));
            let wrong = self.wrong_value(tables, reached, kind)?;

            mir::Expression::Conditional(Box::new(holds), Box::new(written), Box::new(wrong))
        } else {
            boxed(kind, mir::Expression::Field(object(), statics.class, index))?
        };
        // Its first use sets the constants up, or throws what its static constructor did.
        let ready = mir::Expression::Call(statics.function, Vec::new());
        let used = mir::Expression::Then(Box::new(ready), Box::new(used));
        if statics.constructor.is_none() {
            return Some(used);
        }
        let (member, verb) = if writes { ("set", "writes") } else { ("get", "reads") };
        let class = String::from_utf8_lossy(&reached.class).into_owned();
        let name = String::from_utf8_lossy(&reached.member.name).into_owned();
        let message = format!(
            "`{member}` {verb} the storage of {class}::${name}, and the statics of {class} have not run their initial \
             values yet, which `{member}` never runs"
        );
        let started = mir::Expression::Field(object(), statics.class, STARTED);
        let unstarted = throws(Exception::InvalidOperation, message.into_bytes(), gives);

        Some(mir::Expression::Conditional(Box::new(started), Box::new(used), Box::new(unstarted)))
    }

    /// The `TypeError` of a value of another type than the member's `kind`.
    fn wrong_value(&self, tables: &Tables, reached: &Reached, kind: &Concrete) -> Option<mir::Expression> {
        let property = [reached.class.as_slice(), b"::$", &reached.member.name].concat();
        let parts = vec![
            mir::Expression::Text(b"Cannot assign ".to_vec()),
            self.value_name(tables, &mir::Expression::Local(VALUE)),
            mir::Expression::Text([b" to property ".as_slice(), &property, b" of type "].concat()),
            mir::Expression::Text(assigned_type(tables, kind)?),
        ];
        let message = Box::new(mir::Expression::Join(parts));
        let error = Box::new(mir::Expression::Exception(Exception::Type, message));

        Some(mir::Expression::Throw(error, Type::Bool))
    }

    /// What `ClassMembers.hasDefaultValue(declaring, name)` gives of the values `read`, and `defaultValue` of them.
    pub(super) fn initial_read(&self, tables: &Tables, read: Vec<mir::Expression>, value: bool) -> mir::Expression {
        if value {
            self.used.borrow_mut().insert(Specialization(Use::ReadsInitials));
        }
        let function = match tables.reflection(if value { DEFAULT } else { HAS_DEFAULT }) {
            Some(function) => function,
            None => self.initial_function(tables, value),
        };

        mir::Expression::Call(function, read)
    }

    /// The function that reads the initial value of the property the class it is given declares, by its name.
    fn initial_function(&self, tables: &Tables, value: bool) -> mir::FunctionId {
        let gives = if value { Type::Mixed } else { Type::Bool };
        let [class, name] = [mir::Local(0), mir::Local(1)];
        let locals = vec![Type::Text, Type::Text];
        let failed = |exception: Exception, message: Vec<u8>| throws(exception, message, gives);
        let none = |name: &[u8]| {
            let message = [b"`defaultValue` reads a property that has a default, and `", name, b"` has none."].concat();

            if value { failed(Exception::ArgumentOutOfRange, message) } else { mir::Expression::Bool(false) }
        };
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some((members, _)) = listed(tables, &instance) else {
                continue;
            };
            let declared = members.into_iter().filter(|(declaring, _)| *declaring == instance.class.as_slice());
            let found = declared.map(|(_, member)| {
                let does = match &member.initial {
                    None => none(&member.name),
                    Some(_) if !value => mir::Expression::Bool(true),
                    // A pass that has not yet seen the program read initial values holds no function, and its code
                    // is compiled again.
                    Some(initial) => initial
                        .as_ref()
                        .and_then(|initial| boxed_initial(initial, member.written.as_ref()))
                        .unwrap_or_else(|| {
                            let function = tables.initials.get(&(instance.clone(), member.name.clone()));

                            function.map_or_else(|| none(&member.name), |&id| mir::Expression::Call(id, Vec::new()))
                        }),
                };

                (member.name.clone(), does)
            });
            arms.push((text, by_text(found.collect(), name, &none(b""))));
        }
        let found = by_text(arms, class, &none(b""));

        tables.reflecting(if value { DEFAULT } else { HAS_DEFAULT }, 2, locals, gives, found)
    }

    /// What `property.get(receiver)` or `property.set(receiver, value)`, written in the class `caller`, does.
    pub(super) fn property_of_app(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        property: &Expression<'program>,
        read: &[&Expression<'program>],
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let instance = Instance { class: b"sharp\\property".to_vec(), arguments: Vec::new() };
        let refuse = || self.refuse(expression, "This use of a `Property`");
        let (Some(info), Some(caller)) = (self.info(tables, &instance), self.declared_here(tables)) else {
            return refuse();
        };
        let found = [b"declaringClass".as_slice(), b"name"].map(|field| info.fields.get(field).copied());
        let [Some(class), Some(name)] = found else {
            return refuse();
        };
        let held = body.temporary(Type::Object);
        let object = self.expression(body, property)?;
        let part = |index| {
            let held = Box::new(mir::Expression::Local(held));

            mir::Expression::Field(held, info.id, index)
        };
        let [receiver, rest @ ..] = read else {
            return refuse();
        };
        let mut values = vec![self.expression_as(body, receiver, Some(Type::Object))?, part(class.0), part(name.0)];
        for value in rest {
            values.push(self.expression_as(body, value, Some(Type::Mixed))?);
        }
        let writes = values.len() > VALUE.0;
        let what =
            format!("{} {}", if writes { "set property" } else { "get property" }, String::from_utf8_lossy(caller));
        let function = match tables.reflection(&what) {
            Some(function) => function,
            None => {
                let function = self.access_function(tables, writes, false, Some(caller.as_slice()));
                tables.keep_reflection(what, function);

                function
            }
        };
        let used = mir::Expression::Call(function, values);
        let used = mir::Expression::Around(vec![mir::Statement::Set(held, object)], Box::new(used), Vec::new());

        Ok(self.at(expression, used))
    }

    fn access_function(
        &self,
        tables: &Tables,
        writes: bool,
        any_access: bool,
        caller: Option<&[u8]>,
    ) -> mir::FunctionId {
        let gives = if writes { Type::Bool } else { Type::Mixed };
        let unread = || {
            let what = if writes { "`set`" } else { "`get`" };

            let message = vec![
                mir::Expression::Text(format!("{what} of ").into_bytes()),
                mir::Expression::Local(CLASS),
                mir::Expression::Text(b"::$".to_vec()),
                mir::Expression::Local(NAME),
                mir::Expression::Text(b" is not compiled yet.".to_vec()),
            ];
            let error = mir::Expression::Exception(Exception::Error, Box::new(mir::Expression::Join(message)));

            mir::Expression::Throw(Box::new(error), gives)
        };
        let mut locals = vec![Type::Object, Type::Text, Type::Text];
        if writes {
            locals.push(Type::Mixed);
        }
        let parameters = locals.len();
        // The hashes of the class's name and the property's, which the branches compare.
        let [class_hash, name_hash] = [mir::Local(parameters), mir::Local(parameters + 1)];
        locals.extend([Type::Int, Type::Int]);
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some((members, arguments)) = listed(tables, &instance) else {
                continue;
            };
            let found = members.into_iter().map(|(declaring, member)| {
                // A read of one of the standard library's would compile each accessor the library declares.
                if declaring.starts_with(b"sharp\\") {
                    return (member.name.clone(), unread());
                }
                let carried = if member.is_static && declaring == instance.class.as_slice() {
                    instance.arguments.clone()
                } else {
                    Vec::new()
                };
                let declaring = Instance { class: declaring.to_vec(), arguments: carried };
                let class = class_text(tables, &declaring);
                let found = class.and_then(|class| {
                    let reached = Reached { member, declaring, class };
                    let kind = member.written.as_ref()?.with(&arguments)?;
                    if member.is_static {
                        self.static_access(tables, &reached, &kind, writes, any_access, caller)
                    } else if writes {
                        self.member_write(tables, &reached, &kind, any_access, false)
                    } else {
                        self.member_read(tables, &reached, &kind, any_access, false)
                    }
                });

                (member.name.clone(), found.unwrap_or_else(unread))
            });
            // A struct with a backing type declares no `value`, which each has.
            let backed = if writes { None } else { self.backed_read(tables, &instance, &text) };
            let backed = backed.map(|read| (b"value".to_vec(), read));
            let found = found.chain(backed);
            arms.push((text, by_hash(found.collect(), name_hash, NAME, &unread())));
        }
        let mut found = by_hash(arms, class_hash, CLASS, &unread());
        for (held, text) in [(name_hash, NAME), (class_hash, CLASS)] {
            found = hashed(held, text, found);
        }
        let what = match (writes, any_access) {
            (false, false) => READ,
            (false, true) => READ_ANY,
            (true, false) => WRITE,
            (true, true) => FILL,
        };

        match caller {
            None => tables.reflecting(what, parameters, locals, gives, found),
            Some(_) => tables.written(what, parameters, locals, gives, vec![mir::Statement::Return(Some(found))]),
        }
    }

    /// The read of the `value` of the struct `instance` with a backing type, whose class value is `text`. A generic
    /// struct's own class value reads the `value` of each of its objects, whatever type arguments it has.
    fn backed_read(&self, tables: &Tables, instance: &Instance, text: &[u8]) -> Option<mir::Expression> {
        let receiver = || mir::Expression::Local(RECEIVER);
        let read = |of: &Instance| {
            let (kind, value) = self.backed_value(tables, of, receiver())?;
            let value = boxed(&Concrete::Value(kind), value)?;

            self.received(tables, (of, text, b"value"), "readProperty", Type::Mixed, value)
        };
        if self.info(tables, instance).is_some() {
            return read(instance);
        }
        let mut of_it: Vec<&Instance> = tables.classes.keys().filter(|held| held.class == instance.class).collect();
        of_it.sort_unstable();
        let mut reads = of_it.into_iter().filter_map(|of| Some((self.info(tables, of)?.id, read(of)?)));
        let (_, last) = reads.next()?;

        Some(reads.fold(last, |next, (id, value)| {
            let object = Box::new(mir::Expression::Boxed(Type::Object, Box::new(receiver())));

            mir::Expression::Conditional(
                Box::new(mir::Expression::IsOf(vec![id], object)),
                Box::new(value),
                Box::new(next),
            )
        }))
    }

    /// The read or the write of a static member through its `Property`, which runs the accessors a direct use runs.
    fn static_access(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        writes: bool,
        any_access: bool,
        caller: Option<&[u8]>,
    ) -> Option<mir::Expression> {
        let member = reached.member;
        let gives = if writes { Type::Bool } else { Type::Mixed };
        let [gets, _] = member.accessors?;
        let property = [reached.class.as_slice(), b"::$", &member.name].concat();
        let info = self.info(tables, &reached.declaring)?;
        let storage = info.statics.as_ref().and_then(|statics| {
            let (index, _) = statics.fields.get(&member.name).copied()?;

            Some((mir::Expression::Call(statics.function, Vec::new()), statics.class, index))
        });
        if !writes {
            if !any_access {
                match caller {
                    Some(caller)
                        if !reaches(&tables.templates, member.visibility, &reached.declaring.class, caller) =>
                    {
                        return refused_access(tables, member, &reached.declaring, &reached.class, caller, gives);
                    }
                    None if !matches!(member.visibility, b"Public" | b"Internal") => return None,
                    _ => {}
                }
            }
            if !is_boxed(tables, kind) {
                return None;
            }
            if let Some((get, ..)) = self.accessor(tables, &reached.declaring, &member.name) {
                return if read_twice(kind) { None } else { boxed(kind, get.call(Vec::new())) };
            }
            let (object, class, index) = storage?;

            return boxed(kind, mir::Expression::Field(Box::new(object), class, index));
        }
        let refused = |start: &[u8], end: &[u8]| throws(Exception::Error, [start, &property, end].concat(), gives);
        let Some(allowed) = member.writer else {
            return Some(match (gets, storage.is_some()) {
                (true, false) => refused(b"Property ", b" is read-only"),
                (false, _) => refused(b"Cannot modify readonly property ", b""),
                (true, true) => return None,
            });
        };
        if !any_access {
            match caller {
                Some(caller) if !reaches(&tables.templates, allowed, &reached.declaring.class, caller) => {
                    let spelled =
                        |key: &[u8]| Some(String::from_utf8_lossy(&tables.templates.get(key)?.name).replace('.', "\\"));
                    let start =
                        format!("Cannot modify {}(set) property ", String::from_utf8_lossy(allowed).to_lowercase());
                    let end = format!(" from scope {}", spelled(caller)?);

                    return Some(refused(start.as_bytes(), end.as_bytes()));
                }
                None if !matches!(allowed, b"Public" | b"Internal") => return None,
                _ => {}
            }
        }
        let (holds, value) = self.assigned(tables, kind, &mir::Expression::Local(VALUE))?;
        let written = match self.accessor(tables, &reached.declaring, &setter(&member.name)) {
            Some((set, ..)) => set.call(vec![value]),
            None => {
                let (object, class, index) = storage?;

                mir::Expression::SetField(Box::new(object), class, index, Box::new(value))
            }
        };
        let written = mir::Expression::Then(Box::new(written), Box::new(mir::Expression::Bool(true)));
        let wrong = self.wrong_value(tables, reached, kind)?;

        Some(mir::Expression::Conditional(Box::new(holds), Box::new(written), Box::new(wrong)))
    }

    /// The read of the member, `stored` for one a `Field` reads past its visibility and its accessors.
    fn member_read(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        any_access: bool,
        stored: bool,
    ) -> Option<mir::Expression> {
        let member = reached.member;
        let runs = !stored && member.accessors?[0];
        if !(any_access || stored || matches!(member.visibility, b"Public" | b"Internal")) || !is_boxed(tables, kind) {
            return None;
        }
        let receiver = || Box::new(mir::Expression::Local(RECEIVER));
        let value = if runs {
            let (get, ..) = self.accessor(tables, &reached.declaring, &member.name)?;
            if read_twice(kind) {
                return None;
            }
            boxed(kind, get.call(vec![*receiver()]))?
        } else {
            let class = self.info(tables, &reached.declaring)?;
            let (index, _) = class.fields.get(&member.name)?;
            boxed(kind, mir::Expression::Field(receiver(), class.id, *index))?
        };

        self.received(tables, reached.named(), if any_access { "readProperty" } else { "get" }, Type::Mixed, value)
    }

    fn member_write(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        any_access: bool,
        stored: bool,
    ) -> Option<mir::Expression> {
        let member = reached.member;
        let [gets, _] = if stored { [false, false] } else { member.accessors? };
        let property = [reached.class.as_slice(), b"::$", &member.name].concat();
        let refused = |start: &[u8], end: &[u8]| {
            let message = [start, &property, end].concat();

            throws(Exception::Error, message, Type::Bool)
        };
        let field = self.info(tables, &reached.declaring).and_then(|class| {
            let (index, _) = class.fields.get(&member.name)?;

            Some((class.id, *index))
        });
        let what = if any_access { "fill" } else { "set" };
        // `fill` writes a property that has no `set` into its storage.
        let filled = any_access && member.writer.is_none() && field.is_some();
        let Some(writer) = member.writer.or((stored || filled).then_some(b"Private".as_slice())) else {
            let refusal = match (gets, field) {
                (true, None) => refused(b"Property ", b" is read-only"),
                (false, _) => refused(b"Cannot modify readonly property ", b""),
                (true, Some(_)) => return None,
            };

            return self.received(tables, reached.named(), what, Type::Bool, refusal);
        };
        if !(any_access || stored || matches!(writer, b"Public" | b"Internal")) {
            return None;
        }
        let given = || mir::Expression::Local(VALUE);
        let (holds, value) = self.assigned(tables, kind, &given())?;
        let set = if stored { None } else { self.accessor(tables, &reached.declaring, &setter(&member.name)) };
        let written = match set {
            Some((set, ..)) => mir::Statement::Evaluate(set.call(vec![mir::Expression::Local(RECEIVER), value])),
            None => {
                let (class, index) = field?;
                let receiver = Box::new(mir::Expression::Local(RECEIVER));

                mir::Statement::Evaluate(mir::Expression::SetField(receiver, class, index, Box::new(value)))
            }
        };
        let mir::Statement::Evaluate(written) = written else {
            return None;
        };
        let done = Box::new(mir::Expression::Bool(true));
        let written = mir::Expression::Then(Box::new(written), done);
        let wrong = self.wrong_value(tables, reached, kind)?;
        let mut checked = mir::Expression::Conditional(Box::new(holds), Box::new(written), Box::new(wrong));
        // Only the object's creation writes an `init` storage, so one that holds a value takes no other.
        if stored && member.is_init {
            let end = b", which `init` lets the object's creation write once, and it holds a value";
            let message = [b"`set` writes the storage of ".as_slice(), &property, end].concat();
            let held = throws(Exception::InvalidOperation, message, Type::Bool);
            let (class, index) = field?;
            // Without an initial value an empty storage is a null pointer, which a nullable or a number has not.
            checked = match (&member.initial, &member.written) {
                (Some(_), _) => held,
                (None, Some(written)) if !matches!(written, Written::Nullable(_)) && kind.kind().is_counted() => {
                    let receiver = Box::new(mir::Expression::Local(RECEIVER));
                    let written = mir::Expression::IsWritten(receiver, class, index);

                    mir::Expression::Conditional(Box::new(written), Box::new(held), Box::new(checked))
                }
                _ => refused(b"`set` of the storage of ", b" is not compiled yet."),
            };
        }

        self.received(tables, reached.named(), what, Type::Bool, checked)
    }

    /// `done`, once the receiver is an object of the class that declares the member.
    fn received(
        &self,
        tables: &Tables,
        (declaring, class, name): (&Instance, &[u8], &[u8]),
        what: &str,
        gives: Type,
        done: mir::Expression,
    ) -> Option<mir::Expression> {
        let receiver = || Box::new(mir::Expression::Local(RECEIVER));
        let classes = self.classes_extending(tables, declaring)?;
        let property = [class, b"::$", name].concat();
        let start = format!("`{what}` uses the instance property ");
        let message = [start.as_bytes(), &property, b" of a receiver, and was given null."].concat();
        let missing = throws(Exception::Argument, message, gives);
        let start = format!("`{what}` takes a receiver of `").into_bytes();
        let parts = vec![
            mir::Expression::Text([start.as_slice(), class, b"`, and was given `"].concat()),
            mir::Expression::ClassOf(receiver()),
            mir::Expression::Text(b"`.".to_vec()),
        ];
        let message = Box::new(mir::Expression::Join(parts));
        let error = Box::new(mir::Expression::Exception(Exception::Type, message));
        let other = mir::Expression::Throw(error, gives);
        let boxed = mir::Expression::Boxed(Type::Object, receiver());
        let is = mir::Expression::IsOf(classes, Box::new(boxed));
        let checked = mir::Expression::Conditional(Box::new(is), Box::new(done), Box::new(other));
        let null = mir::Expression::IsNull(receiver());

        Some(mir::Expression::Conditional(Box::new(null), Box::new(missing), Box::new(checked)))
    }

    /// Whether the value of any type `value` may be written where the type is `kind`, and what is then written, or
    /// none for a type whose check is not compiled.
    pub(super) fn assigned(
        &self,
        tables: &Tables,
        kind: &Concrete,
        value: &mir::Expression,
    ) -> Option<(mir::Expression, mir::Expression)> {
        if !is_boxed(tables, kind) {
            return None;
        }
        // An `int` is assigned to a `float` as the `float` it equals.
        if matches!(kind, Concrete::Value(Type::Float)) {
            let is = |kind| mir::Expression::IsKind(kind, Box::new(value.clone()));
            let read = |kind| mir::Expression::Unboxed(kind, Box::new(value.clone()));
            let widened = mir::Expression::IntToFloat(Box::new(read(Type::Int)));
            let taken =
                mir::Expression::Conditional(Box::new(is(Type::Int)), Box::new(widened), Box::new(read(Type::Float)));

            return Some((mir::Expression::Or(Box::new(is(Type::Int)), Box::new(is(Type::Float))), taken));
        }
        if let Concrete::Nullable(inner) = kind
            && matches!(**inner, Concrete::Value(Type::Float))
        {
            let (holds, read) = self.assigned(tables, inner, value)?;
            let null = || Box::new(mir::Expression::IsNull(Box::new(value.clone())));
            let none = Box::new(mir::Expression::Null(Type::MaybeFloat));
            let read = mir::Expression::Conditional(null(), none, Box::new(mir::Expression::Some(Box::new(read))));

            return Some((mir::Expression::Or(null(), Box::new(holds)), read));
        }

        self.taken(tables, kind, value)
    }
}

/// The initial value `default` of a member written as `written`, as a value of any type: the empty collection a `[:]` writes
/// is a `Map`, which the array PHP reads it as is too.
fn boxed_initial(default: &Fallback, written: Option<&Written>) -> Option<mir::Expression> {
    let (Fallback::EmptyList, Some(Written::Map(key, _))) = (default, written) else {
        return boxed_default(default);
    };
    let key = match key.as_ref() {
        Written::Value(key @ (Type::Int | Type::Text)) => *key,
        _ => return boxed_default(default),
    };
    let shape = any_shape(&Concrete::Map(Box::new(Concrete::Value(key)), Box::new(Concrete::Value(Type::Mixed))))?;
    let empty = mir::Expression::Table { key, values: mir::Element::Mixed, entries: Vec::new() };

    Some(mir::Expression::Collected(shape, Box::new(empty)))
}

/// The value `field` holds, of the type `kind`, as a value of any type, or none for a collection no shape reads.
pub(super) fn boxed(kind: &Concrete, field: mir::Expression) -> Option<mir::Expression> {
    let held = kind.kind();
    let or_null = |present| {
        mir::Expression::Conditional(
            Box::new(mir::Expression::IsNull(Box::new(field.clone()))),
            Box::new(mir::Expression::Null(Type::Mixed)),
            Box::new(present),
        )
    };

    Some(match kind {
        Concrete::Nullable(inner) if is_collection(inner) => or_null(boxed(inner, field.clone())?),
        _ if is_collection(kind) => mir::Expression::Collected(shape_of_held(any_shape(kind)?, held), Box::new(field)),
        _ if held == Type::Mixed => field,
        _ if held.is_maybe() => {
            or_null(mir::Expression::Boxed(present(held), Box::new(mir::Expression::Unwrap(Box::new(field.clone())))))
        }
        _ => mir::Expression::Boxed(held, Box::new(field)),
    })
}

/// Whether `boxed` reads a value of the type twice, which would run an accessor twice.
fn read_twice(kind: &Concrete) -> bool {
    kind.kind().is_maybe() || matches!(kind, Concrete::Nullable(inner) if is_collection(inner))
}

fn is_collection(kind: &Concrete) -> bool {
    matches!(kind, Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_))
}

/// What a use of `member` of `declaring` by the class `caller`, which its visibility keeps out, throws.
fn refused_access(
    tables: &Tables,
    member: &Member,
    declaring: &Instance,
    class: &[u8],
    caller: &[u8],
    gives: Type,
) -> Option<mir::Expression> {
    let visibility = String::from_utf8_lossy(member.visibility).to_lowercase();
    let property = [class, b"::$", &member.name].concat();
    let start = format!("Cannot access {visibility} property ");
    let mut message = [start.as_bytes(), &property].concat();
    if member.visibility != b"Internal" {
        return Some(throws(Exception::Error, message, gives));
    }
    let spelled = |key: &[u8]| Some(String::from_utf8_lossy(&tables.templates.get(key)?.name).replace('.', "\\"));
    let owner = spelled(&declaring.class)?;
    let namespace = owner.rsplit_once('\\').map_or("", |(namespace, _)| namespace);
    message.extend(format!(" from {}, outside namespace {namespace}", spelled(caller)?).into_bytes());

    Some(throws(Exception::InvalidOperation, message, gives))
}

/// Whether a value of the type `kind` is held as a value of any type: a built-in type, a collection a shape reads, an
/// object of a class, an interface, a struct or an enum, or one of them or null.
pub(super) fn is_boxed(tables: &Tables, kind: &Concrete) -> bool {
    match kind {
        Concrete::Value(_) => true,
        Concrete::Object(instance) => {
            tables.templates.contains_key(&instance.class)
                || instance.arguments.is_empty() && tables.interfaces.contains_key(&instance.class)
        }
        Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_) => any_shape(kind).is_some(),
        Concrete::Nullable(inner) => !matches!(**inner, Concrete::Nullable(_)) && is_boxed(tables, inner),
        _ => false,
    }
}

/// The name the message of a refused write gives the type `kind`, or none for one whose name is not followed.
fn assigned_type(tables: &Tables, kind: &Concrete) -> Option<Vec<u8>> {
    let scalar = |kind: Type| match kind {
        Type::Int => Some("int"),
        Type::Float => Some("float"),
        Type::Bool => Some("bool"),
        Type::Text => Some("string"),
        _ => None,
    };
    let class = |instance: &Instance| class_text(tables, instance);

    match kind {
        Concrete::Value(kind) => scalar(*kind).map(|name| name.as_bytes().to_vec()),
        Concrete::Object(instance) => class(instance),
        Concrete::Nullable(inner) => match &**inner {
            Concrete::Value(Type::Text) => Some(b"string?".to_vec()),
            Concrete::Value(kind @ (Type::Int | Type::Float | Type::Bool)) => {
                Some(format!("?{}", scalar(*kind)?).into_bytes())
            }
            Concrete::Object(instance) => Some([b"?".as_slice(), &class(instance)?].concat()),
            inner if is_collection(inner) => type_text(&tables.templates, &tables.interfaces, kind),
            _ => None,
        },
        _ if is_collection(kind) => type_text(&tables.templates, &tables.interfaces, kind),
        _ => None,
    }
}

/// The type of the value a `T?` that is not counted holds.
fn present(maybe: Type) -> Type {
    match maybe {
        Type::MaybeFloat => Type::Float,
        Type::MaybeBool => Type::Bool,
        _ => Type::Int,
    }
}

/// The name a message gives the class of `instance`, as its class value holds it.
fn class_text(tables: &Tables, instance: &Instance) -> Option<Vec<u8>> {
    type_text(&tables.templates, &tables.interfaces, &Concrete::Object(instance.clone()))
}

fn throws(exception: Exception, message: Vec<u8>, gives: Type) -> mir::Expression {
    let message = Box::new(mir::Expression::Text(message));

    mir::Expression::Throw(Box::new(mir::Expression::Exception(exception, message)), gives)
}

/// `then`, once the `held` local holds the hash of the text in `text`.
fn hashed(held: mir::Local, text: mir::Local, then: mir::Expression) -> mir::Expression {
    let hash = mir::Expression::Runtime("sharp_text_hash", Type::Int, vec![mir::Expression::Local(text)]);
    let hash = mir::Expression::Assign(held, Box::new(hash));

    mir::Expression::Then(Box::new(hash), Box::new(then))
}

/// What the arm of the name the `text` local holds does, found by its hash, which the `held` local holds, whose
/// comparisons cost no more as a program gains names, as those of long names do.
fn by_hash(
    arms: Vec<(Vec<u8>, mir::Expression)>,
    held: mir::Local,
    text: mir::Local,
    none: &mir::Expression,
) -> mir::Expression {
    let mut arms: Vec<(i64, Vec<u8>, mir::Expression)> =
        arms.into_iter().map(|(name, does)| (mir::text_hash(&name).cast_signed(), name, does)).collect();
    arms.sort_by_key(|(hash, _, _)| *hash);

    halved(arms, held, text, none)
}

fn halved(
    mut arms: Vec<(i64, Vec<u8>, mir::Expression)>,
    held: mir::Local,
    text: mir::Local,
    none: &mir::Expression,
) -> mir::Expression {
    if arms.len() > 2 {
        let middle = arms.get(arms.len() / 2).map_or(0, |(hash, _, _)| *hash);
        let below = arms.partition_point(|(hash, _, _)| *hash < middle);
        if below > 0 {
            let upper = arms.split_off(below);
            let hash = Box::new(mir::Expression::Local(held));
            let middle = Box::new(mir::Expression::Int(middle));
            let less = mir::Expression::Binary(mir::Binary::Less, Type::Int, hash, middle);
            let lower = Box::new(halved(arms, held, text, none));

            return mir::Expression::Conditional(Box::new(less), lower, Box::new(halved(upper, held, text, none)));
        }
    }

    // Two names can share a hash, so each arm compares the names.
    arms.into_iter().fold(none.clone(), |found, (_, name, does)| {
        let name = Box::new(mir::Expression::Text(name));
        let held = Box::new(mir::Expression::Local(text));
        let same = mir::Expression::Binary(mir::Binary::Equal, Type::Text, held, name);

        mir::Expression::Conditional(Box::new(same), Box::new(does), Box::new(found))
    })
}
