//! `Property.get(receiver)` and `Property.set(receiver, value)`, and a `Field`'s: the read and the write of a member
//! by its name, spec section 25. What they refuse, they say as the engine says it. The standard library's
//! `Internal.readProperty` and `Internal.fill` reach a member whatever its access, as `Sharp.Data` fills an entity.

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::Unsupported;
use super::members::Member;
use super::members::classes;
use super::members::listed;
use super::reflect::boxed_default;
use super::setter;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Exception;
use crate::mir::Type;

const READ: &str = "read";
const WRITE: &str = "write";
const READ_ANY: &str = "readProperty";
const FILL: &str = "fill";
const HAS_DEFAULT: &str = "has default";
const DEFAULT: &str = "default";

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
            None => self.access_function(body.tables, false, any_access),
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
            None => self.access_function(body.tables, true, any_access),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// What `ClassMembers.hasDefaultValue(declaring, name)` gives of the values `read`, and `defaultValue` of them.
    pub(super) fn initial_read(&self, tables: &Tables, read: Vec<mir::Expression>, value: bool) -> mir::Expression {
        let function = match tables.reflection(if value { DEFAULT } else { HAS_DEFAULT }) {
            Some(function) => function,
            None => self.initial_function(tables, value),
        };

        mir::Expression::Call(function, read)
    }

    /// The function that reads the initial value of the property the class it is given declares, by its name. A value
    /// that runs code is not compiled yet.
    fn initial_function(&self, tables: &Tables, value: bool) -> mir::FunctionId {
        let gives = if value { Type::Mixed } else { Type::Bool };
        let [class, name] = [mir::Local(0), mir::Local(1)];
        let [class_hash, name_hash] = [mir::Local(2), mir::Local(3)];
        let locals = vec![Type::Text, Type::Text, Type::Int, Type::Int];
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
                    Some(initial) => initial.as_ref().and_then(boxed_default).unwrap_or_else(|| {
                        let message = b"A default value that runs code is not compiled yet.".to_vec();

                        failed(Exception::Error, message)
                    }),
                };

                (member.name.clone(), does)
            });
            arms.push((text, by_hash(found.collect(), name_hash, name, &none(b""))));
        }
        let mut found = by_hash(arms, class_hash, class, &none(b""));
        for (held, text) in [(name_hash, name), (class_hash, class)] {
            found = hashed(held, text, found);
        }

        tables.reflecting(if value { DEFAULT } else { HAS_DEFAULT }, 2, locals, gives, found)
    }

    fn access_function(&self, tables: &Tables, writes: bool, any_access: bool) -> mir::FunctionId {
        let gives = if writes { Type::Bool } else { Type::Mixed };
        let unread = || {
            let what = if writes { "`set`" } else { "`get`" };

            throws(Exception::Error, format!("{what} of this property is not compiled yet.").into_bytes(), gives)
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
                let declaring = Instance { class: declaring.to_vec(), arguments: Vec::new() };
                let class = class_text(tables, &declaring);
                let found = class.and_then(|class| {
                    let reached = Reached { member, declaring, class };
                    let kind = member.written.as_ref()?.with(&arguments)?;
                    if writes {
                        self.member_write(tables, &reached, &kind, any_access)
                    } else {
                        self.member_read(tables, &reached, &kind, any_access)
                    }
                });

                (member.name.clone(), found.unwrap_or_else(unread))
            });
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

        tables.reflecting(what, parameters, locals, gives, found)
    }

    fn member_read(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        any_access: bool,
    ) -> Option<mir::Expression> {
        let member = reached.member;
        let runs = member.accessors?[0];
        if !(any_access || matches!(member.visibility, b"Public" | b"Internal")) || !is_boxed(tables, kind) {
            return None;
        }
        let receiver = || Box::new(mir::Expression::Local(RECEIVER));
        let held = kind.kind();
        let value = if runs {
            let (get, ..) = self.accessor(tables, &reached.declaring, &member.name)?;
            // A `T?` that is not counted is read twice, which would run the accessor twice.
            if held.is_maybe() {
                return None;
            }
            mir::Expression::Boxed(held, Box::new(get.call(vec![*receiver()])))
        } else {
            let class = self.info(tables, &reached.declaring)?;
            let (index, _) = class.fields.get(&member.name)?;
            let field = mir::Expression::Field(receiver(), class.id, *index);
            match held {
                Type::Mixed => field,
                _ if held.is_maybe() => mir::Expression::Conditional(
                    Box::new(mir::Expression::IsNull(Box::new(field.clone()))),
                    Box::new(mir::Expression::Null(Type::Mixed)),
                    Box::new(mir::Expression::Boxed(present(held), Box::new(mir::Expression::Unwrap(Box::new(field))))),
                ),
                _ => mir::Expression::Boxed(held, Box::new(field)),
            }
        };

        self.received(tables, reached, if any_access { "readProperty" } else { "get" }, Type::Mixed, value)
    }

    fn member_write(
        &self,
        tables: &Tables,
        reached: &Reached,
        kind: &Concrete,
        any_access: bool,
    ) -> Option<mir::Expression> {
        let member = reached.member;
        let [gets, _] = member.accessors?;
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
        let Some(writer) = member.writer.or(filled.then_some(b"Private".as_slice())) else {
            let refusal = match (gets, field) {
                (true, None) => refused(b"Property ", b" is read-only"),
                (false, _) => refused(b"Cannot modify readonly property ", b""),
                (true, Some(_)) => return None,
            };

            return self.received(tables, reached, what, Type::Bool, refusal);
        };
        if !(any_access || matches!(writer, b"Public" | b"Internal")) {
            return None;
        }
        let given = || mir::Expression::Local(VALUE);
        let (holds, value) = self.assigned(tables, kind, &given())?;
        let written = match self.accessor(tables, &reached.declaring, &setter(&member.name)) {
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
        let parts = vec![
            mir::Expression::Text(b"Cannot assign ".to_vec()),
            self.value_name(tables, &given()),
            mir::Expression::Text([b" to property ".as_slice(), &property, b" of type "].concat()),
            mir::Expression::Text(assigned_type(tables, kind)?),
        ];
        let message = Box::new(mir::Expression::Join(parts));
        let error = Box::new(mir::Expression::Exception(Exception::Type, message));
        let wrong = mir::Expression::Throw(error, Type::Bool);
        let checked = mir::Expression::Conditional(Box::new(holds), Box::new(written), Box::new(wrong));

        self.received(tables, reached, what, Type::Bool, checked)
    }

    /// `done`, once the receiver is an object of the class that declares the member.
    fn received(
        &self,
        tables: &Tables,
        reached: &Reached,
        what: &str,
        gives: Type,
        done: mir::Expression,
    ) -> Option<mir::Expression> {
        let receiver = || Box::new(mir::Expression::Local(RECEIVER));
        let classes = self.classes_extending(tables, &reached.declaring.class)?;
        let property = [reached.class.as_slice(), b"::$", &reached.member.name].concat();
        let start = format!("`{what}` uses the instance property ");
        let message = [start.as_bytes(), &property, b" of a receiver, and was given null."].concat();
        let missing = throws(Exception::Argument, message, gives);
        let start = format!("`{what}` takes a receiver of `").into_bytes();
        let parts = vec![
            mir::Expression::Text([start.as_slice(), &reached.class, b"`, and was given `"].concat()),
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
    fn assigned(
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

        self.taken(tables, kind, value)
    }
}

/// Whether a value of the type `kind` is held as a value of any type: a built-in type, an object of a class, or one of
/// them or null.
fn is_boxed(tables: &Tables, kind: &Concrete) -> bool {
    match kind {
        Concrete::Value(_) => true,
        Concrete::Object(instance) => {
            let class = tables.templates.get(&instance.class);

            instance.arguments.is_empty() && class.is_some_and(|class| class.kind == Kind::Class)
        }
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
            Concrete::Value(kind @ (Type::Int | Type::Bool)) => Some(format!("?{}", scalar(*kind)?).into_bytes()),
            Concrete::Object(instance) => Some([b"?".as_slice(), &class(instance)?].concat()),
            _ => None,
        },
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
