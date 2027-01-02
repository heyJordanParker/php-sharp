//! `Class<T>.createInstance(arguments)`: a new object of the class a class value names, created by its constructor with
//! a `List` of values of any type, spec section 25. What it refuses, it says as the engine says it.

use mago_syntax::cst::Expression;

use super::Body;
use super::CONSTRUCTOR;
use super::Concrete;
use super::Declared;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::Unsupported;
use super::any::collection_test;
use super::any::is_built_in;
use super::bound;
use super::closure;
use super::inheritance;
use super::members::classes;
use super::members::thrown;
use super::reflect::by_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

const CREATE: &str = "createInstance";
const NAMED: &str = "valueName";

impl<'program> Front<'program, '_> {
    /// What `Internal.createInstance` gives for the class value of `object` and the values of `arguments`.
    pub(super) fn created(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        object: &Expression<'program>,
        arguments: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let values = vec![
            self.expression(body, object)?,
            self.expression_as(body, arguments, Some(Type::List(Element::Mixed)))?,
        ];
        let function = match body.tables.reflection(CREATE) {
            Some(function) => function,
            None => self.create_function(body.tables),
        };
        let made = mir::Expression::Call(function, values);

        Ok(match self.type_of(body, expression)? {
            Type::Mixed => mir::Expression::Boxed(Type::Object, Box::new(made)),
            _ => made,
        })
    }

    fn create_function(&self, tables: &Tables) -> mir::FunctionId {
        let [held, given] = [0, 1].map(mir::Local);
        let unread = || thrown("`createInstance` of this class is not compiled yet.", Type::Object);
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let declared = tables.templates.get(&instance.class).or_else(|| tables.interfaces.get(&instance.class));
            let Some(declared) = declared else {
                continue;
            };
            let found = self.creation(tables, declared, &instance, &text, given);
            arms.push((text, found.unwrap_or_else(unread)));
        }
        let found = by_text(arms, held, &unread());
        let locals = vec![Type::Text, Type::List(Element::Mixed)];

        tables.reflecting(CREATE, 2, locals, Type::Object, found)
    }

    /// The creation of an object of `declared`, whose class value is `text`, or none where it is not compiled.
    fn creation(
        &self,
        tables: &Tables,
        declared: &Declared,
        instance: &Instance,
        text: &[u8],
        given: mir::Local,
    ) -> Option<mir::Expression> {
        let refused = |reason: Vec<mir::Expression>| {
            let start = [b"`createInstance` cannot create ".as_slice(), text, b": "].concat();
            let parts = std::iter::once(mir::Expression::Text(start)).chain(reason);
            let message = parts.chain([mir::Expression::Text(b".".to_vec())]).collect();
            let error = mir::Expression::Exception(mir::Exception::Argument, Box::new(mir::Expression::Join(message)));

            mir::Expression::Throw(Box::new(error), Type::Object)
        };
        let said = |words: &[u8]| mir::Expression::Text(words.to_vec());
        if tables.interfaces.contains_key(&instance.class) {
            return Some(refused(vec![said(b"it is an interface")]));
        }
        if declared.kind == Kind::Enum || declared.kind == Kind::Union {
            return Some(refused(vec![said(b"it is an enum")]));
        }
        if declared.is_abstract {
            return Some(refused(vec![said(b"it is abstract")]));
        }
        if declared.impure_construction {
            let words = [
                declared.name.as_slice(),
                b"'s constructor has an effect, so createInstance can't build it".as_slice(),
            ]
            .concat();
            let error = mir::Expression::Exception(mir::Exception::Argument, Box::new(mir::Expression::Text(words)));

            return Some(mir::Expression::Throw(Box::new(error), Type::Object));
        }
        let reflected = declared.reflected.as_ref();
        // The caller reaches the constructor as a direct `new` would, which is not followed for a narrower one.
        if reflected.is_some_and(|reflected| !reflected.reached()) {
            return None;
        }
        let arguments = bound(&declared.type_parameters, &instance.arguments)?;
        let parameters = reflected.map_or(&[][..], |reflected| reflected.parameters.as_slice());
        let class = self.info(tables, instance)?;
        let constructor = self.method_of(tables, instance, CONSTRUCTOR, Vec::new())?;
        if constructor.variadic.is_some() || constructor.parameters.len() != parameters.len() {
            return None;
        }
        let required = parameters.iter().take_while(|parameter| parameter.default.is_none()).count();
        let most = parameters.len();
        let count = || mir::Expression::Count(Box::new(mir::Expression::Local(given)));
        let int = |value: usize| mir::Expression::Int(i64::try_from(value).unwrap_or(i64::MAX));
        let compare =
            |operator, left, right| mir::Expression::Binary(operator, Type::Int, Box::new(left), Box::new(right));
        let present = |position: usize| compare(mir::Binary::Less, int(position), count());
        let argument = |position: usize| {
            let list = Box::new(mir::Expression::Local(given));

            mir::Expression::Index(list, Box::new(int(position)), Type::Mixed)
        };
        let mut values = Vec::new();
        let mut checks = Vec::new();
        for (position, parameter) in parameters.iter().enumerate() {
            let kind = parameter.written.with(&arguments)?;
            let (holds, value) = self.taken(tables, &kind, &argument(position))?;
            let message = vec![
                mir::Expression::Text([b"its parameter `".as_slice(), &parameter.name, b"` takes "].concat()),
                mir::Expression::Text(parameter.spelled.clone()?),
                said(b", and was given "),
                self.value_name(tables, &argument(position)),
            ];
            let wrong = mir::Expression::Unary(mir::Unary::Not, Box::new(holds));
            checks.push((mir::Expression::And(Box::new(present(position)), Box::new(wrong)), refused(message)));
            values.push(match &parameter.default {
                Some(default) => {
                    let default = self.defaulted(tables, default, &kind)?;

                    mir::Expression::Conditional(Box::new(present(position)), Box::new(value), Box::new(default))
                }
                None => value,
            });
        }
        let made = mir::Expression::New(class.id, constructor.id, values);
        let made = checks.into_iter().rev().fold(made, |next, (wrong, error)| {
            mir::Expression::Conditional(Box::new(wrong), Box::new(error), Box::new(next))
        });
        let counted = |few: bool| {
            let bound = if few { required } else { most };
            let how = match (required == most, few) {
                (true, _) => "",
                (false, true) => "at least ",
                (false, false) => "at most ",
            };
            let plural = if bound == 1 { "" } else { "s" };
            let taken = format!("its constructor takes {how}{bound} argument{plural}, and was given ");
            let start = taken.into_bytes();

            refused(vec![mir::Expression::Text(start), mir::Expression::IntToText(Box::new(count()))])
        };
        let many = compare(mir::Binary::Greater, count(), int(most));
        let made = mir::Expression::Conditional(Box::new(many), Box::new(counted(false)), Box::new(made));
        let few = compare(mir::Binary::Less, count(), int(required));

        Some(mir::Expression::Conditional(Box::new(few), Box::new(counted(true)), Box::new(made)))
    }

    /// Whether the value of any type `value` is of the type `kind`, and what it is read as, or none for a type whose
    /// test is not compiled.
    pub(super) fn taken(
        &self,
        tables: &Tables,
        kind: &Concrete,
        value: &mir::Expression,
    ) -> Option<(mir::Expression, mir::Expression)> {
        let held = || Box::new(value.clone());

        Some(match kind {
            Concrete::Value(Type::Mixed) => (mir::Expression::Bool(true), value.clone()),
            Concrete::Value(kind @ (Type::Bool | Type::Int | Type::Float | Type::Text)) => {
                (mir::Expression::IsKind(*kind, held()), mir::Expression::Unboxed(*kind, held()))
            }
            Concrete::Object(instance) => {
                let classes = self.classes_extending(tables, instance)?;

                (mir::Expression::IsOf(classes, held()), mir::Expression::Unboxed(Type::Object, held()))
            }
            Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_) => {
                let read = mir::Expression::Call(self.collection_read(tables, kind)?, vec![value.clone()]);
                let null = mir::Expression::IsNull(Box::new(read.clone()));

                (mir::Expression::Unary(mir::Unary::Not, Box::new(null)), read)
            }
            Concrete::Nullable(inner) => {
                let (holds, read) = self.taken(tables, inner, value)?;
                let null = || Box::new(mir::Expression::IsNull(held()));
                let wider = kind.kind();
                let read = if wider == inner.kind() { read } else { mir::Expression::Some(Box::new(read)) };

                (
                    mir::Expression::Or(null(), Box::new(holds)),
                    mir::Expression::Conditional(null(), Box::new(mir::Expression::Null(wider)), Box::new(read)),
                )
            }
            _ => return None,
        })
    }

    /// The function that reads a value of any type as the collection `kind`, or gives null where it is none.
    fn collection_read(&self, tables: &Tables, kind: &Concrete) -> Option<mir::FunctionId> {
        let what = format!("collection {kind:?}");
        if let Some(function) = tables.reflection(&what) {
            return Some(function);
        }
        let held = kind.kind();
        let [value, result, problems, listed, index, element] = [0, 1, 2, 3, 4, 5].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let give = |given| mir::Statement::Return(Some(given));
        let problem = Type::Table { text: true, values: mir::Element::Counted };
        let mut locals = vec![Type::Mixed, held, problem];
        let body = if is_built_in(kind) {
            vec![mir::Statement::If {
                condition: collection_test(kind, *read(value), result, problems)?,
                then: vec![give(*read(result))],
                otherwise: vec![give(mir::Expression::Null(held))],
            }]
        } else {
            let (Concrete::List(inner), Type::List(elements)) = (kind, held) else {
                return None;
            };
            let (holds, taken) = self.taken(tables, inner, &read(element))?;
            let not = |test| mir::Expression::Unary(mir::Unary::Not, Box::new(test));
            let refused = |test| mir::Statement::If {
                condition: not(test),
                then: vec![give(mir::Expression::Null(held))],
                otherwise: Vec::new(),
            };
            let one = Box::new(mir::Expression::Int(1));
            locals.extend([Type::List(mir::Element::Mixed), Type::Int, Type::Mixed]);

            vec![
                refused(mir::Expression::Parsed(b"La".to_vec(), read(value), listed, problems)),
                mir::Statement::Set(index, mir::Expression::Int(0)),
                mir::Statement::Set(result, mir::Expression::List(elements, Vec::new())),
                mir::Statement::Loop {
                    condition: mir::Expression::Binary(
                        mir::Binary::Less,
                        Type::Int,
                        read(index),
                        Box::new(mir::Expression::Count(read(listed))),
                    ),
                    body: vec![
                        mir::Statement::Set(element, mir::Expression::Index(read(listed), read(index), Type::Mixed)),
                        refused(holds),
                        mir::Statement::Append(mir::Place::Local(result), taken),
                    ],
                    step: vec![mir::Statement::Set(
                        index,
                        mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), one),
                    )],
                    test_first: true,
                },
                give(*read(result)),
            ]
        };
        let function = tables.written("collection", 1, locals, held, body);
        tables.keep_reflection(what, function);

        Some(function)
    }

    /// The class `class`, or the struct or the enum, and each class that extends it, or each that implements it where it
    /// is an interface.
    pub(super) fn classes_extending(&self, tables: &Tables, instance: &Instance) -> Option<Vec<mir::ClassId>> {
        let (templates, class) = (&tables.templates, instance.class.as_slice());
        let declared = templates.get(class);
        let interface = tables.interfaces.contains_key(class);
        if declared.is_none() && !interface {
            return None;
        }
        // A case of an enum with data is a class of its own.
        let case = |key: &[u8]| {
            declared.is_some_and(|declared| declared.kind == Kind::Union)
                && key.strip_prefix(class).is_some_and(|case| case.starts_with(b"\\"))
        };
        let implements = |key: &[u8]| {
            interface
                && inheritance::lineage(templates, key).iter().any(|found| {
                    closure(&tables.interfaces, &found.implements, &[]).iter().any(|held| held.class == class)
                })
        };
        let of_it = |key: &[u8]| inheritance::is_a(templates, key, class) || case(key) || implements(key);
        let mut keys: Vec<&Vec<u8>> = templates.keys().filter(|key| of_it(key)).collect();
        // What extends a generic class is not followed to its type arguments.
        if !instance.arguments.is_empty() {
            return if keys.len() == 1 { Some(vec![self.info(tables, instance)?.id]) } else { None };
        }
        keys.sort_unstable();
        let classes = keys.into_iter().map(|key| {
            let instance = Instance { class: key.clone(), arguments: Vec::new() };

            self.info(tables, &instance).map(|info| info.id)
        });

        classes.collect()
    }

    /// The name a message gives the value of any type `value`: a built-in type's, `true`, `false`, `null`, or an
    /// object's class.
    pub(super) fn value_name(&self, tables: &Tables, value: &mir::Expression) -> mir::Expression {
        // One function names every value: it compares with each class, so inlined it grows with every message.
        let function = match tables.reflection(NAMED) {
            Some(function) => function,
            None => {
                let name = self.name_of_value(tables, &mir::Expression::Local(mir::Local(0)));

                tables.reflecting(NAMED, 1, vec![Type::Mixed], Type::Text, name)
            }
        };

        mir::Expression::Call(function, vec![value.clone()])
    }

    fn name_of_value(&self, tables: &Tables, value: &mir::Expression) -> mir::Expression {
        let held = || Box::new(value.clone());
        let said = |words: &[u8]| Box::new(mir::Expression::Text(words.to_vec()));
        let named: Vec<(mir::ClassId, Vec<u8>)> = classes(tables)
            .into_iter()
            .filter_map(|(instance, text)| Some((self.info(tables, &instance)?.id, text)))
            .collect();
        let mut name = class_name(&named, value);
        for (kind, words) in [(Type::Int, &b"int"[..]), (Type::Float, b"float"), (Type::Text, b"string")] {
            let is = mir::Expression::IsKind(kind, held());
            name = mir::Expression::Conditional(Box::new(is), said(words), Box::new(name));
        }
        let truth = mir::Expression::Conditional(
            Box::new(mir::Expression::Unboxed(Type::Bool, held())),
            said(b"true"),
            said(b"false"),
        );
        let is = mir::Expression::IsKind(Type::Bool, held());
        name = mir::Expression::Conditional(Box::new(is), Box::new(truth), Box::new(name));

        mir::Expression::Conditional(Box::new(mir::Expression::IsNull(held())), said(b"null"), Box::new(name))
    }
}

/// The text of the class of the object `value` holds, or `array` for one of none, halved on the classes so that a
/// program of many classes nests no deeper than the compiler's stack takes.
fn class_name(classes: &[(mir::ClassId, Vec<u8>)], value: &mir::Expression) -> mir::Expression {
    let is = |classes: &[(mir::ClassId, Vec<u8>)]| {
        let ids = classes.iter().map(|(id, _)| *id).collect();

        Box::new(mir::Expression::IsOf(ids, Box::new(value.clone())))
    };
    match classes {
        [] => mir::Expression::Text(b"array".to_vec()),
        [(_, text)] => {
            let said = Box::new(mir::Expression::Text(text.clone()));

            mir::Expression::Conditional(is(classes), said, Box::new(class_name(&[], value)))
        }
        _ => {
            let (lower, upper) = classes.split_at(classes.len() / 2);
            let below = Box::new(class_name(lower, value));

            mir::Expression::Conditional(is(lower), below, Box::new(class_name(upper, value)))
        }
    }
}
