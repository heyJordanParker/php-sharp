//! `Any`, a value of any type: what holds one as it is, and what goes in as one.

use mago_names::binding::Binding;
use mago_span::HasSpan;
use mago_syntax::cst::Array;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::ListPatternElement;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::TypePattern;

use super::Body;
use super::Concrete;
use super::Front;
use super::Instance;
use super::Kind;
use super::Tables;
use super::Unsupported;
use super::attributes::answers_to;
use super::inheritance;
use super::members::classes;
use super::reflect::by_text;
use super::shape_of;
use super::stored;
use super::tuple_type;
use super::type_of::type_text;
use super::values;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

impl<'program> Front<'program, '_> {
    /// The literal where `kind` holds values of any type, or none when `kind` holds another.
    pub(super) fn any_literal(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        array: &Array<'program>,
        kind: Type,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let any = Some(Type::Mixed);
        match kind {
            Type::List(mir::Element::Mixed) => {
                let mut items = Vec::new();
                for element in array.elements.iter() {
                    items.push(match element {
                        ArrayElement::Value(element) => (false, element.value),
                        ArrayElement::Variadic(element) => (true, element.value),
                        _ => return self.refuse(expression, "A literal that has keys or holes"),
                    });
                }

                Ok(Some(self.listed(body, expression, Type::Mixed, &items)?))
            }
            Type::Table { text, values: mir::Element::Mixed } => {
                let key = if text { Type::Text } else { Type::Int };
                let mut entries = Vec::new();
                for element in array.elements.iter() {
                    let ArrayElement::KeyValue(element) = element else {
                        return self.refuse(expression, "A literal that spreads");
                    };
                    let held = match self.backed_key(body, element.key)? {
                        Some((_, value)) => value,
                        None => self.expression_as(body, element.key, Some(key))?,
                    };
                    entries.push((held, Some(self.expression_as(body, element.value, any)?)));
                }

                Ok(Some(mir::Expression::Table { key, values: mir::Element::Mixed, entries }))
            }
            // A literal whose values are of different types is a `List` or a `Map` of values of any type.
            Type::Mixed => {
                let keyed =
                    array.colon.is_some() || array.elements.iter().any(|it| matches!(it, ArrayElement::KeyValue(_)));
                // A literal that is a `Set` stays one.
                if !keyed && self.table_of(body, expression)?.is_some() {
                    return Ok(Some(self.boxed(body, expression)?));
                }
                let (inner, shape): (_, &[u8]) = match array.elements.iter().next() {
                    _ if !keyed => (Type::List(mir::Element::Mixed), b"La"),
                    Some(ArrayElement::KeyValue(first)) if self.written_key(body, first.key)? == Type::Int => {
                        (Type::Table { text: false, values: mir::Element::Mixed }, b"Mia")
                    }
                    _ => (Type::Table { text: true, values: mir::Element::Mixed }, b"Msa"),
                };
                let literal = self.any_literal(body, expression, array, inner)?;

                Ok(literal.map(|literal| mir::Expression::Collected(shape.to_vec(), Box::new(literal))))
            }
            _ => Ok(None),
        }
    }

    /// The type of the key a value of any type holds for `expression`.
    fn written_key(&self, body: &mut Body<'_>, expression: &Expression<'program>) -> Result<Type, Unsupported> {
        match self.backed_key(body, expression)? {
            Some((kind, _)) => Ok(kind),
            None => self.type_of(body, expression),
        }
    }

    /// The `value` of the backed struct `expression` gives, which is its text as a key of a value of any type, spec
    /// section 10, or none where it gives another.
    fn backed_key(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<Option<(Type, mir::Expression)>, Unsupported> {
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments);
        let Some(Concrete::Object(instance)) = found else {
            return Ok(None);
        };
        if self.backed_value(body.tables, &instance, mir::Expression::Null(Type::Object)).is_none() {
            return Ok(None);
        }
        let object = self.expression(body, expression)?;

        Ok(self.backed_value(body.tables, &instance, object))
    }

    /// The `value` of the object of the backed struct `instance` that `object` gives, and its type.
    fn backed_value(
        &self,
        tables: &Tables,
        instance: &Instance,
        object: mir::Expression,
    ) -> Option<(Type, mir::Expression)> {
        let backed = tables.templates.get(&instance.class).is_some_and(|held| held.kind == Kind::Struct && held.backed);
        let class = self.info(tables, instance).filter(|_| backed)?;
        if let Some(&(index, kind)) = class.fields.get(b"value".as_slice()) {
            return Some((kind, mir::Expression::Field(Box::new(object), class.id, index)));
        }
        let getter = self.method_of(tables, instance, b"value", Vec::new())?;

        Some((getter.returns?, mir::Expression::Call(getter.id, vec![object])))
    }

    /// The `Map` a `Map` keyed by a backed struct is as a value of any type: keyed by each key's value, as an array is.
    fn backed_map(
        &self,
        body: &Body<'_>,
        found: &Concrete,
        kind: Type,
        written: mir::Expression,
    ) -> Option<mir::Expression> {
        let Concrete::Map(key, value) = found else {
            return None;
        };
        let Concrete::Object(instance) = key.as_ref() else {
            return None;
        };
        let [map, keys, index, held, result] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let (given, backing) = self.backed_value(body.tables, instance, *read(held))?;
        if !matches!(given, Type::Int | Type::Text) {
            return None;
        }
        let converted = Concrete::Map(Box::new(Concrete::Value(given)), value.clone());
        let shape = any_shape(&converted)?;
        let slot = value.kind();
        let table = Type::Table { text: given == Type::Text, values: slot.element() };
        let put = mir::Statement::Evaluate(mir::Expression::Put(
            Box::new(mir::Place::Local(result)),
            Box::new(backing),
            Some(Box::new(stored(*read(map), *read(held), Type::Object, slot))),
            given,
        ));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let count = Box::new(mir::Expression::Count(read(keys)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![mir::Statement::Set(held, mir::Expression::Index(read(keys), read(index), Type::Object)), put],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let locals = vec![kind, Type::List(Type::Object.element()), Type::Int, Type::Object, table];
        let function = vec![
            mir::Statement::Set(keys, mir::Expression::Keys(read(map), Type::Object, None)),
            mir::Statement::Set(index, mir::Expression::Int(0)),
            mir::Statement::Set(
                result,
                mir::Expression::Table { key: given, values: slot.element(), entries: Vec::new() },
            ),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];
        let function = body.tables.written("backed", 1, locals, table, function);

        Some(mir::Expression::Collected(shape, Box::new(mir::Expression::Call(function, vec![written]))))
    }

    /// What `expression` is held as. A built-in's `T|false` holds the `T` alone: its failure is the absence of the
    /// value, so the `false` is no part of what is held.
    fn held(&self, body: &Body<'_>, expression: &Expression<'_>) -> Option<Concrete> {
        let given = self.checked.types().expression_type(expression);
        if !given.is_falsable() {
            return self.concrete(given, body.arguments);
        }
        let kept: Vec<_> = given.types.iter().filter(|atomic| !atomic.is_false()).cloned().collect();

        self.concrete(&given.clone_with_types(kept), body.arguments)
    }

    /// `expression` as a value of any type.
    pub(super) fn boxed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        // The table of `HttpHeaders` is the runtime's own value of any type, which the engine declares an array.
        if self.calls_native(expression, b"headers") {
            return self.expression(body, expression);
        }
        let kind = self.type_of(body, expression)?;
        let written = self.expression(body, expression)?;

        self.boxed_as(body, expression, kind, written)
    }

    /// `written`, what `expression` gives as a `kind`, as a value of any type.
    pub(super) fn boxed_as(
        &self,
        body: &Body<'_>,
        expression: &Expression<'_>,
        kind: Type,
        written: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        match kind {
            Type::Mixed => Ok(written),
            Type::Int
            | Type::Float
            | Type::Bool
            | Type::Text
            | Type::Object
            | Type::MaybeInt
            | Type::MaybeFloat
            | Type::MaybeBool => Ok(mir::Expression::Boxed(kind, Box::new(written))),
            // A collection goes in as the array PHP reads it as.
            Type::List(_) | Type::Table { .. } => {
                let found = self.held(body, expression);
                if found.as_ref().is_some_and(|found| any_shape(found).is_none())
                    && let Some(found) = found.as_ref()
                    && let Some(converted) = self.backed_map(body, found, kind, written.clone())
                {
                    return Ok(converted);
                }
                let Some(shape) = found.as_ref().and_then(any_shape) else {
                    return self.refuse(expression, "A collection of functions or tuples as an `Any`");
                };

                Ok(mir::Expression::Collected(shape_of_held(shape, kind), Box::new(written)))
            }
            // A function goes in as its closure, which holds its type.
            // A function plain PHP gives is held as it is.
            Type::Function(_) if self.is_plain_call(body, expression) => Ok(written),
            Type::Function(_) => Ok(mir::Expression::Boxed(Type::Object, Box::new(written))),
            _ => self.refuse(expression, "A value of this type as an `Any`"),
        }
    }

    /// What reads `expression` as the value of any type it is held as, whatever the checker narrowed it to, or none
    /// when it is held as another type.
    pub(super) fn raw(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let named = match expression.unparenthesized() {
            Expression::ConstantAccess(name)
                if matches!(self.checked.names().binding(&name.name), Some(Binding::Local(_))) =>
            {
                body.read(name.name.value())
            }
            _ => None,
        };
        // A collection plain PHP gave is an array, which `is` and `as` read as it stands.
        let shape = self.held(body, expression).and_then(|found| any_shape(&found));
        let collected = |written: mir::Expression, kind| {
            shape.map(|shape| mir::Expression::Collected(shape_of_held(shape, kind), Box::new(written)))
        };
        if let Some((read, kind)) = named {
            return Ok(match kind {
                Type::Mixed => Some(read),
                Type::List(_) | Type::Table { .. } => collected(read, kind),
                _ => None,
            });
        }
        match self.type_of(body, expression) {
            Ok(Type::Mixed) => Ok(Some(self.expression(body, expression)?)),
            Ok(kind @ (Type::List(_) | Type::Table { .. })) => Ok(collected(self.expression(body, expression)?, kind)),
            _ => Ok(None),
        }
    }

    /// Whether the value of any type `held` holds is of the type `hint` names, and what reads it as that type.
    fn type_test(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        hint: &Hint<'_>,
    ) -> Result<(mir::Expression, mir::Expression, Type), Unsupported> {
        // A union takes a value that one of its types takes, and gives it as it is held.
        if let Hint::Union(union) = hint {
            let (left, ..) = self.type_test(body, held, union.left)?;
            let (right, ..) = self.type_test(body, held, union.right)?;
            let test = mir::Expression::Or(Box::new(left), Box::new(right));

            return Ok((test, mir::Expression::Local(held), Type::Mixed));
        }
        // An intersection takes a value that every one of its types takes, and gives it as an object.
        if let Hint::Intersection(intersection) = hint {
            let (left, ..) = self.type_test(body, held, intersection.left)?;
            let (right, ..) = self.type_test(body, held, intersection.right)?;
            let test = mir::Expression::And(Box::new(left), Box::new(right));
            let read = mir::Expression::Unboxed(Type::Object, Box::new(mir::Expression::Local(held)));

            return Ok((test, read, Type::Object));
        }
        // A `T?` takes null beside what `T` takes, and gives the value as it is held.
        if let Hint::Nullable(nullable) = hint {
            let (of_it, ..) = self.type_test(body, held, nullable.hint)?;
            let null = mir::Expression::IsNull(Box::new(mir::Expression::Local(held)));
            let test = mir::Expression::Or(Box::new(null), Box::new(of_it));

            return Ok((test, mir::Expression::Local(held), Type::Mixed));
        }
        let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();
        let found = self.written(hint, &scope)?.with(body.arguments);
        let value = Box::new(mir::Expression::Local(held));
        let class_value = matches!(hint, Hint::Generic(generic) if generic.name.value == b"Class");
        if let Some(classed) = self.class_value_test(body, held, hint) {
            return Ok(classed);
        }
        // An `Iterable<T>` is a type of its own, or the library's interface of that name.
        let iterable = match &found {
            Some(Concrete::Iterable(element)) => Some(vec![(**element).clone()]),
            Some(Concrete::Object(instance)) if instance.class == super::ITERABLE && !instance.arguments.is_empty() => {
                Some(instance.arguments.clone())
            }
            _ => None,
        };
        // A class value is held as its name. The standard library alone reads one back, from what the build wrote.
        let (test, kind) = match found {
            Some(Concrete::Value(kind @ (Type::Bool | Type::Int | Type::Float | Type::Text | Type::Object)))
                if !class_value || self.checked.file().is_standard_library =>
            {
                (mir::Expression::IsKind(kind, value.clone()), kind)
            }
            Some(Concrete::Object(instance)) if instance.arguments.is_empty() => {
                (mir::Expression::IsOf(self.classes_of(body, hint, &instance.class)?, value.clone()), Type::Object)
            }
            Some(Concrete::Object(instance))
                if iterable.is_none() && body.tables.interfaces.contains_key(&instance.class) =>
            {
                (mir::Expression::IsOf(self.implementers(body, hint, &instance)?, value.clone()), Type::Object)
            }
            // A `List` or a `Map` of built-in values is read into one of its own, which tells whether it fits.
            Some(found @ (Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_))) if is_built_in(&found) => {
                let kind = found.kind();
                let read = body.temporary(kind);
                let problems = body.temporary(Type::Table { text: true, values: mir::Element::Counted });
                let Some(test) = collection_test(&found, (*value).clone(), read, problems) else {
                    return self.refuse(hint, "A type test of an `Any` for this type");
                };

                return Ok((test, mir::Expression::Local(read), kind));
            }
            // A `List` of objects is one whose every element is of the class, which a function reads.
            Some(found @ Concrete::List(_)) => {
                let (Some(fits), Some(read)) =
                    (body.tables.objects_fit(&found), body.tables.collection_taken(&found, b""))
                else {
                    return self.refuse(hint, "A type test of an `Any` for this type");
                };
                let test = mir::Expression::Call(fits, vec![(*value).clone()]);

                return Ok((test, mir::Expression::Call(read, vec![*value]), found.kind()));
            }
            Some(Concrete::Tuple(elements)) => return self.tuple_test(body, held, hint, &elements),
            // An object is an `Iterable<T>` when its class names it, with the type argument it was made with.
            Some(Concrete::Iterable(_) | Concrete::Object(_)) if iterable.is_some() => {
                let wanted = iterable.unwrap_or_default();
                let mut found: Vec<_> = body
                    .tables
                    .classes
                    .iter()
                    .filter(|(instance, info)| {
                        body.tables.templates.get(&instance.class).is_some_and(|template| {
                            let given = template.iterates.as_ref().and_then(|written| written.with(&info.arguments));

                            given.is_some_and(|given| wanted == [given])
                        })
                    })
                    .map(|(_, info)| info.id)
                    .collect();
                found.sort_unstable_by_key(|class| class.0);
                (mir::Expression::IsOf(found, value.clone()), Type::Object)
            }
            // A function's type is the text its closure's class holds.
            Some(found @ Concrete::Function(..)) => {
                let Some(written) = type_text(&body.tables.templates, &body.tables.interfaces, &found) else {
                    return self.refuse(hint, "A type test of an `Any` for this type");
                };
                let wanted = mir::Expression::Text(written);
                let asked = vec![(*value).clone(), wanted];
                let test = mir::Expression::Runtime("sharp_function_is", Type::Bool, asked);

                return Ok((test, mir::Expression::Unboxed(Type::Object, value), found.kind()));
            }
            // A type argument that takes null takes it beside what its type takes.
            Some(Concrete::Nullable(taken))
                if matches!(*taken, Concrete::Value(Type::Bool | Type::Int | Type::Float | Type::Text)) =>
            {
                let null = mir::Expression::IsNull(value.clone());
                let of_it = mir::Expression::IsKind(taken.kind(), value.clone());

                (mir::Expression::Or(Box::new(null), Box::new(of_it)), taken.kind().maybe())
            }
            _ => return self.refuse(hint, "A type test of an `Any` for this type"),
        };

        Ok((test, mir::Expression::Unboxed(kind, value), kind))
    }

    /// What `type_test` gives for `Class<T>` of a class or an interface named alone, or of `Object`, `Any` or `Any?`,
    /// spec section 25: a `string` that names a class value of one, by PHP#'s dots or PHP's backslashes, read as the
    /// text a class value holds it by.
    fn class_value_test(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        hint: &Hint<'_>,
    ) -> Option<(mir::Expression, mir::Expression, Type)> {
        let Hint::Generic(generic) = hint else {
            return None;
        };
        let mut arguments = generic.type_arguments.arguments.iter();
        let (b"Class", Some(argument), None) = (generic.name.value, arguments.next(), arguments.next()) else {
            return None;
        };
        let argument = match argument {
            Hint::Nullable(nullable) if matches!(nullable.hint, Hint::Mixed(_)) => nullable.hint,
            argument => argument,
        };
        let named = match self.collection_values(body, argument) {
            Some(named) => named,
            None => self.class_values(body, argument)?,
        };
        let text = body.temporary(Type::Text);
        let found = body.temporary(Type::Text);
        let arms = named.into_iter().flat_map(|written| {
            let dotted: Vec<u8> = written.iter().map(|&byte| if byte == b'\\' { b'.' } else { byte }).collect();
            let value = mir::Expression::Text(written.clone());
            let other = (dotted != written).then(|| (dotted, value.clone()));

            std::iter::once((written, value)).chain(other)
        });
        let matched = by_text(arms.collect(), text, &mir::Expression::Null(Type::Text));
        let read = mir::Expression::Unboxed(Type::Text, Box::new(mir::Expression::Local(held)));
        let null = mir::Expression::IsNull(Box::new(mir::Expression::Local(found)));
        let matched = mir::Expression::Then(
            Box::new(mir::Expression::Assign(text, Box::new(read))),
            Box::new(mir::Expression::Then(
                Box::new(mir::Expression::Assign(found, Box::new(matched))),
                Box::new(mir::Expression::Unary(mir::Unary::Not, Box::new(null))),
            )),
        );
        let string = mir::Expression::IsKind(Type::Text, Box::new(mir::Expression::Local(held)));
        let fits = mir::Expression::And(Box::new(string), Box::new(matched));

        Some((fits, mir::Expression::Local(found), Type::Text))
    }

    /// The class values of the classes and interfaces that are what `argument` names: a class, an interface, `Object`,
    /// or `Any`, which every type's class value is.
    fn class_values(&self, body: &Body<'_>, argument: &Hint<'_>) -> Option<Vec<Vec<u8>>> {
        // Which class values name a type, and which of them a class is.
        let (every, class) = match argument {
            Hint::Mixed(_) => (true, None),
            Hint::Object(_) => (false, None),
            Hint::Identifier(name) if self.checked.names().resolve(name).is_some() => {
                let key = self.checked.names().get(name).to_ascii_lowercase();
                let interface = body.tables.interfaces.contains_key(&key);
                if !interface && !body.tables.templates.contains_key(&key) {
                    return None;
                }

                (false, Some(key))
            }
            _ => return None,
        };
        let wanted = class.map(|key| {
            type_text(
                &body.tables.templates,
                &body.tables.interfaces,
                &Concrete::Object(Instance { class: key, arguments: Vec::new() }),
            )
        });
        let mut named: Vec<Vec<u8>> = classes(body.tables)
            .into_iter()
            .filter(|(instance, _)| match &wanted {
                Some(Some(wanted)) => answers_to(body.tables, &instance.class).contains(wanted),
                _ => true,
            })
            .map(|(_, text)| text)
            .collect();
        if every {
            named.extend([&b"int"[..], b"float", b"bool", b"string"].map(<[u8]>::to_vec));
        }

        Some(named)
    }

    /// The class values of the collections the program names that are what `argument` names, or none where it names no
    /// collection. A bare `List`, `Map` or `Set` is every one of its kind, and `Iterable<T>` every one that gives a `T`,
    /// spec section 25.
    fn collection_values(&self, body: &Body<'_>, argument: &Hint<'_>) -> Option<Vec<Vec<u8>>> {
        let bare = match argument {
            Hint::Identifier(name) => Some(name.value()).filter(|name| matches!(*name, b"List" | b"Map" | b"Set")),
            _ => None,
        };
        let wanted = match argument {
            Hint::Generic(_) => {
                let scope: Vec<Vec<u8>> = body.arguments.iter().map(|(name, _)| name.clone()).collect();

                Some(self.written(argument, &scope).ok()?.with(body.arguments)?)
            }
            _ => None,
        };
        let collection =
            matches!(wanted, Some(Concrete::List(_) | Concrete::Map(..) | Concrete::Set(_) | Concrete::Iterable(_)));
        if bare.is_none() && !collection {
            return None;
        }
        let fits = |held: &Concrete| match (bare, &wanted) {
            (Some(b"List"), _) => matches!(held, Concrete::List(_)),
            (Some(b"Map"), _) => matches!(held, Concrete::Map(..)),
            (Some(_), _) => matches!(held, Concrete::Set(_)),
            (None, Some(wanted)) => within(held, wanted),
            (None, None) => false,
        };
        let text = |held: &Concrete| type_text(&body.tables.templates, &body.tables.interfaces, held);

        Some(body.tables.named.iter().filter(|held| fits(held)).filter_map(text).collect())
    }

    /// Whether the value of any type `held` holds is a `List` of one value of each of the `elements`, and what reads it
    /// as that tuple.
    pub(super) fn tuple_test(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        at: &impl HasSpan,
        elements: &[Concrete],
    ) -> Result<(mir::Expression, mir::Expression, Type), Unsupported> {
        let kinds: Vec<Type> = elements.iter().map(Concrete::kind).collect();
        if !kinds.iter().all(|kind| matches!(kind, Type::Int | Type::Float | Type::Bool | Type::Text)) {
            return self.refuse(at, "A type test of an `Any` for this type");
        }
        let any = Concrete::List(Box::new(Concrete::Value(Type::Mixed)));
        let Some(shape) = any_shape(&any) else {
            return self.refuse(at, "A type test of an `Any` for this type");
        };
        let read = body.temporary(any.kind());
        let problems = body.temporary(Type::Table { text: true, values: mir::Element::Counted });
        let list = || Box::new(mir::Expression::Local(read));
        let at = |index: i64| mir::Expression::Index(list(), Box::new(mir::Expression::Int(index)), Type::Mixed);
        let count = mir::Expression::Binary(
            mir::Binary::Equal,
            Type::Int,
            Box::new(mir::Expression::Count(list())),
            Box::new(mir::Expression::Int(i64::try_from(kinds.len()).unwrap_or(i64::MAX))),
        );
        let fits = (0..).zip(&kinds).fold(count, |fits, (index, kind)| {
            let is = mir::Expression::IsKind(*kind, Box::new(at(index)));
            mir::Expression::And(Box::new(fits), Box::new(is))
        });
        let value = Box::new(mir::Expression::Local(held));
        let listed = mir::Expression::Parsed(shape, value, read, problems);
        let test = mir::Expression::And(Box::new(listed), Box::new(fits));
        let values = (0..).zip(&kinds).map(|(index, kind)| mir::Expression::Unboxed(*kind, Box::new(at(index))));
        let values = values.collect();
        let tuple = self.tuple(body, &kinds, values);

        Ok((test, tuple, tuple_type(kinds)))
    }

    /// The class and each class that extends it.
    pub(super) fn classes_of(
        &self,
        body: &Body<'_>,
        hint: &Hint<'_>,
        class: &[u8],
    ) -> Result<Vec<mir::ClassId>, Unsupported> {
        let templates = &body.tables.templates;
        // A library class the program never compiles has no object, so no value is one.
        if class.starts_with(b"sharp\\")
            && !templates.contains_key(class)
            && !body.tables.interfaces.contains_key(class)
        {
            return Ok(Vec::new());
        }
        // An enum's case is an object of the enum's class, as an object of a class or a struct is.
        let kind = templates.get(class).map(|template| &template.kind);
        let interface = body.tables.interfaces.contains_key(class);
        if !interface && !matches!(kind, Some(Kind::Class | Kind::Struct | Kind::Enum)) {
            return self.refuse(hint, "A type test of an `Any` for this type");
        }
        let implements = |key: &[u8]| {
            interface
                && inheritance::lineage(templates, key).iter().any(|found| {
                    super::closure(&body.tables.interfaces, &found.implements, &[])
                        .iter()
                        .any(|held| held.class == class)
                })
        };
        let mut keys: Vec<&Vec<u8>> =
            templates.keys().filter(|key| inheritance::is_a(templates, key, class) || implements(key)).collect();
        keys.sort_unstable();
        let mut classes = Vec::new();
        for key in keys {
            let instance = super::Instance { class: key.clone(), arguments: Vec::new() };
            let Some(info) = self.info(body.tables, &instance) else {
                return self.refuse(hint, "A type test of an `Any` for a class that a generic class extends");
            };
            classes.push(info.id);
        }

        Ok(classes)
    }

    /// The classes that implement `wanted`, an interface with the type arguments it names.
    fn implementers(
        &self,
        body: &Body<'_>,
        hint: &Hint<'_>,
        wanted: &super::Instance,
    ) -> Result<Vec<mir::ClassId>, Unsupported> {
        let templates = &body.tables.templates;
        let mut keys: Vec<&Vec<u8>> = templates
            .keys()
            .filter(|key| {
                inheritance::lineage(templates, key)
                    .iter()
                    .any(|found| super::closure(&body.tables.interfaces, &found.implements, &[]).contains(wanted))
            })
            .collect();
        keys.sort_unstable();
        let mut classes = Vec::new();
        for key in keys {
            let instance = super::Instance { class: key.clone(), arguments: Vec::new() };
            let Some(info) = self.info(body.tables, &instance) else {
                return self.refuse(hint, "A type test of an `Any` for a class that a generic class extends");
            };
            classes.push(info.id);
        }

        Ok(classes)
    }

    /// The classes whose objects `hint` takes, where it names classes, structs and interfaces alone.
    pub(super) fn object_classes(
        &self,
        body: &Body<'_>,
        hint: &Hint<'_>,
    ) -> Result<Option<Vec<mir::ClassId>>, Unsupported> {
        Ok(match hint {
            Hint::Parenthesized(inner) => self.object_classes(body, inner.hint)?,
            Hint::Union(union) => {
                let left = self.object_classes(body, union.left)?;
                let right = self.object_classes(body, union.right)?;

                left.zip(right).map(|(mut classes, more)| {
                    classes.extend(more);

                    classes
                })
            }
            Hint::Identifier(name) if self.checked.names().resolve(name).is_some() => {
                let class = self.checked.names().get(name).to_ascii_lowercase();
                let named = body.tables.interfaces.contains_key(&class)
                    || body
                        .tables
                        .templates
                        .get(&class)
                        .is_some_and(|template| matches!(template.kind, Kind::Class | Kind::Struct));
                if named { Some(self.classes_of(body, hint, &class)?) } else { None }
            }
            _ => None,
        })
    }

    /// Whether the value of any type `held` holds matches `pattern`.
    pub(super) fn any_pattern(
        &self,
        body: &mut Body<'_>,
        held: mir::Local,
        subject: &Expression<'_>,
        pattern: &Pattern<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        match pattern {
            Pattern::Value(Expression::Literal(Literal::Null(_))) => {
                Ok(mir::Expression::IsNull(Box::new(mir::Expression::Local(held))))
            }
            Pattern::Type(TypePattern { hint, fields: None, properties: None, variable }) => {
                let (test, read, kind) = self.type_test(body, held, hint)?;
                let Some(variable) = variable else {
                    return Ok(test);
                };
                if matches!(hint, Hint::Nullable(_)) {
                    return self.refuse(subject, "A name for a `T?` found in an `Any`");
                }
                let local = body.declare(variable.value, kind);
                let named = mir::Expression::Assign(local, Box::new(read));
                let named = mir::Expression::Then(Box::new(named), Box::new(mir::Expression::Bool(true)));

                Ok(mir::Expression::And(Box::new(test), Box::new(named)))
            }
            // A written value is matched by a value of its own type.
            Pattern::Value(value @ Expression::Literal(literal)) => {
                let kind = match literal {
                    Literal::Integer(_) => Type::Int,
                    Literal::Float(_) => Type::Float,
                    Literal::True(_) | Literal::False(_) => Type::Bool,
                    Literal::String(_) => Type::Text,
                    Literal::Null(_) => return self.refuse(subject, "This pattern of an `Any`"),
                };
                let read = Box::new(mir::Expression::Local(held));
                let test = mir::Expression::IsKind(kind, read.clone());
                let unboxed = Box::new(mir::Expression::Unboxed(kind, read));
                let written = Box::new(self.expression(body, value)?);
                let equal = mir::Expression::Binary(mir::Binary::Equal, kind, unboxed, written);

                Ok(mir::Expression::And(Box::new(test), Box::new(equal)))
            }
            Pattern::List(list) => {
                let any = Concrete::List(Box::new(Concrete::Value(Type::Mixed)));
                let Some(shape) = any_shape(&any) else {
                    return self.refuse(subject, "This pattern of an `Any`");
                };
                let read = body.temporary(any.kind());
                let problems = body.temporary(Type::Table { text: true, values: mir::Element::Counted });
                let value = Box::new(mir::Expression::Local(held));
                let listed = mir::Expression::Parsed(shape, value, read, problems);
                let count = i64::try_from(list.elements.len()).unwrap_or(i64::MAX);
                let counted = mir::Expression::Binary(
                    mir::Binary::Equal,
                    Type::Int,
                    Box::new(mir::Expression::Count(Box::new(mir::Expression::Local(read)))),
                    Box::new(mir::Expression::Int(count)),
                );
                let mut test = mir::Expression::And(Box::new(listed), Box::new(counted));
                for (index, element) in (0..).zip(list.elements.iter()) {
                    let ListPatternElement::Pattern(pattern) = element else {
                        return self.refuse(subject, "A rest in a pattern of an `Any`");
                    };
                    let each = body.temporary(Type::Mixed);
                    let at = mir::Expression::Index(
                        Box::new(mir::Expression::Local(read)),
                        Box::new(mir::Expression::Int(index)),
                        Type::Mixed,
                    );
                    let taken = mir::Expression::Assign(each, Box::new(at));
                    let matched = self.pattern(body, each, subject, pattern)?;
                    let matched = mir::Expression::Then(Box::new(taken), Box::new(matched));
                    test = mir::Expression::And(Box::new(test), Box::new(matched));
                }

                Ok(test)
            }
            _ => self.refuse(subject, "This pattern of an `Any`"),
        }
    }

    /// `value as Type` of a value of any type: the value where it is of the type, and null where it is not.
    pub(super) fn converted(
        &self,
        body: &mut Body<'_>,
        value: &Expression<'program>,
        hint: &Hint<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        if let Some(found) = self.enum_of_object(body, value, hint)? {
            return Ok(found);
        }
        // A value of one type is asked as the value of any type it boxes into.
        let written = match self.raw(body, value)? {
            Some(written) => written,
            None => self.expression_as(body, value, Some(Type::Mixed))?,
        };
        let held = body.temporary(Type::Mixed);
        let (test, read, kind) = self.type_test(body, held, hint)?;
        let null = mir::Expression::Null(kind.maybe());
        let read = if kind.maybe().is_maybe() { mir::Expression::Some(Box::new(read)) } else { read };
        let chosen = mir::Expression::Conditional(Box::new(test), Box::new(read), Box::new(null));

        Ok(mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(written))), Box::new(chosen)))
    }
}

/// Whether a value of any type is the `List`, `Map` or `Set` of built-in values `found` names, and reads it into
/// `read`, where `problems` holds each part that does not fit. None for a type no shape reads.
fn collection_test(
    found: &Concrete,
    value: mir::Expression,
    read: mir::Local,
    problems: mir::Local,
) -> Option<mir::Expression> {
    let shape = any_shape(found)?;
    let mut test = mir::Expression::Parsed(shape, Box::new(value.clone()), read, problems);
    // A list, the empty one included, is no `Map` of `string` keys, spec section 12.
    if matches!(found, Concrete::Map(key, _) if key.kind() == Type::Text) {
        let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![value.clone()]);
        let list = Box::new(mir::Expression::Int(3));
        let listed = mir::Expression::Binary(mir::Binary::Equal, Type::Int, Box::new(asked), list);
        let keyed = mir::Expression::Unary(mir::Unary::Not, Box::new(listed));
        test = mir::Expression::And(Box::new(keyed), Box::new(test));
    }
    // Neither is a `Map`, or an array keyed as one, a `Set`.
    if matches!(found, Concrete::Set(_)) {
        let asked = mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![value]);
        let keyed = Box::new(mir::Expression::Int(1));
        let other = mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, Box::new(asked), keyed);
        test = mir::Expression::And(Box::new(other), Box::new(test));
    }

    Some(test)
}

impl Tables {
    /// The function a wrapper calls to take a value of any type as the `List`, `Map` or `Set` of built-in values, the
    /// `List` or `Map` of objects, or the function or tuple `found` names, which throws the `TypeError` `told` says where the value does not fit.
    /// None for a type no shape reads.
    pub(super) fn collection_taken(&self, found: &Concrete, told: &[u8]) -> Option<mir::FunctionId> {
        if let Concrete::Nullable(taken) = found
            && self.accepted_by(taken).is_some()
        {
            return self.nullable_object_taken(taken, told);
        }
        match found {
            Concrete::Function(..) => return self.function_taken(found, false, told),
            Concrete::Nullable(taken) if matches!(**taken, Concrete::Function(..)) => {
                return self.function_taken(taken, true, told);
            }
            Concrete::Map(key, value) if !is_built_in(found) => return self.map_taken(found, key, value, false, told),
            Concrete::Nullable(taken) if let Concrete::Map(key, value) = &**taken && !is_built_in(taken) => {
                return self.map_taken(taken, key, value, true, told);
            }
            Concrete::Tuple(elements) => return self.tuple_taken(found, elements, false, told),
            Concrete::Nullable(taken) if let Concrete::Tuple(elements) = &**taken => {
                return self.tuple_taken(taken, elements, true, told);
            }
            _ => (),
        }
        if !is_built_in(found) {
            return self.objects_taken(found, told);
        }
        let kind = found.kind();
        let problems = Type::Table { text: true, values: mir::Element::Counted };
        let test = collection_test(found, mir::Expression::Local(mir::Local(0)), mir::Local(1), mir::Local(2))?;
        // No array is a `null`, so PHP's own check of the value throws the `TypeError`, as it does for a class.
        let refused =
            mir::Expression::Checked(NULL, Box::new(mir::Expression::Local(mir::Local(0))), told.to_vec(), Vec::new());
        let body = vec![mir::Statement::If {
            condition: test,
            then: vec![mir::Statement::Return(Some(mir::Expression::Local(mir::Local(1))))],
            otherwise: vec![
                mir::Statement::Evaluate(refused),
                mir::Statement::Return(Some(mir::Expression::Null(kind))),
            ],
        }];

        Some(self.written("collection", 1, vec![Type::Mixed, kind, problems], kind, body))
    }

    /// As [`Tables::collection_taken`], for a `T?` of a class: null, or an object checked to be of its class.
    fn nullable_object_taken(&self, taken: &Concrete, told: &[u8]) -> Option<mir::FunctionId> {
        let classes = self.accepted_by(taken)?;
        let shown = type_text(&self.templates, &self.interfaces, taken).unwrap_or_default();
        let value = Box::new(mir::Expression::Local(mir::Local(0)));
        let object = mir::Expression::Instance(value.clone(), classes, shown, told.to_vec());
        let body = vec![
            mir::Statement::If {
                condition: mir::Expression::IsNull(value),
                then: vec![mir::Statement::Return(Some(mir::Expression::Null(Type::Object)))],
                otherwise: Vec::new(),
            },
            mir::Statement::Return(Some(object)),
        ];

        Some(self.written("nullable", 1, vec![Type::Mixed], Type::Object, body))
    }

    /// As [`Tables::collection_taken`], for a function, which is a lambda of the program of PHP# of that type, or null
    /// where `nullable` takes it. A closure of plain PHP is taken as a lambda that calls it.
    fn function_taken(&self, taken: &Concrete, nullable: bool, told: &[u8]) -> Option<mir::FunctionId> {
        let written = type_text(&self.templates, &self.interfaces, taken)?;
        let value = || Box::new(mir::Expression::Local(mir::Local(0)));
        let kind = taken.kind();
        let mut body = Vec::new();
        if nullable {
            body.push(mir::Statement::If {
                condition: mir::Expression::IsNull(value()),
                then: vec![mir::Statement::Return(Some(mir::Expression::Null(kind)))],
                otherwise: Vec::new(),
            });
        }
        let asked = vec![*value(), mir::Expression::Text(written)];
        body.push(mir::Statement::If {
            condition: mir::Expression::Runtime("sharp_function_is", Type::Bool, asked),
            then: vec![mir::Statement::Return(Some(mir::Expression::Unboxed(Type::Object, value())))],
            otherwise: Vec::new(),
        });
        if let Some(made) = self.closure_taken(taken) {
            body.push(mir::Statement::If {
                condition: mir::Expression::Runtime("sharp_closure_is_plain", Type::Bool, vec![*value()]),
                then: vec![mir::Statement::Return(Some(made))],
                otherwise: Vec::new(),
            });
        }
        // No value passes the mask of no type, so this throws.
        body.push(mir::Statement::Evaluate(mir::Expression::Checked(0, value(), told.to_vec(), Vec::new())));
        body.push(mir::Statement::Return(Some(mir::Expression::Null(kind))));

        Some(self.written("function", 1, vec![Type::Mixed], kind, body))
    }

    /// As [`Tables::collection_taken`], for a `Map` of values that no shape reads, such as objects, each of which is
    /// checked to be of its type, or null where `nullable` takes it. None for a key that is no `int` or `string`.
    fn map_taken(
        &self,
        taken: &Concrete,
        key: &Concrete,
        value: &Concrete,
        nullable: bool,
        told: &[u8],
    ) -> Option<mir::FunctionId> {
        let (Concrete::Value(key_kind @ (Type::Int | Type::Text)), kind) = (key, taken.kind()) else {
            return None;
        };
        let key_kind = *key_kind;
        let any = Concrete::Map(Box::new(key.clone()), Box::new(Concrete::Value(Type::Mixed)));
        let [given, listed, problems, result, index, keys, values, name, entered] =
            [0, 1, 2, 3, 4, 5, 6, 7, 8].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let number = |number| Box::new(mir::Expression::Int(number));
        let entry = mir::Expression::Index(read(values), read(index), Type::Mixed);
        let held = self.given_as(value, value.kind(), entry, told)?;
        let named = Box::new(mir::Expression::Index(read(keys), read(index), key_kind));
        let place = Box::new(mir::Place::Local(result));
        let put = mir::Expression::Put(place, named, Some(Box::new(held)), key_kind);
        let count = Box::new(mir::Expression::Count(read(keys)));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), number(1));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![mir::Statement::Evaluate(put)],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let Type::Table { values: element, .. } = kind else {
            return None;
        };
        let mut body = Vec::new();
        if nullable {
            body.push(mir::Statement::If {
                condition: mir::Expression::IsNull(read(given)),
                then: vec![mir::Statement::Return(Some(mir::Expression::Null(kind)))],
                otherwise: Vec::new(),
            });
        }
        // No value passes the mask of no type, so each of these throws, naming the type of what it is given.
        let refused = |local| mir::Statement::Evaluate(mir::Expression::Checked(0, read(local), told.to_vec(), Vec::new()));
        let mut unfit = Vec::new();
        // The array is refused by its first key that is no `int`, where it has one.
        if key_kind == Type::Int {
            let fits = mir::Expression::IsKind(Type::Int, read(name));
            let each = mir::Statement::ForEach {
                array: given,
                site: Some((Vec::new(), 0)),
                key: Some(name),
                value: entered,
                body: vec![mir::Statement::If { condition: fits, then: Vec::new(), otherwise: vec![refused(name)] }],
            };
            // Only an array that is no list has a key that is no `int`.
            let asked = Box::new(mir::Expression::Runtime("sharp_parse_kind", Type::Int, vec![*read(given)]));
            unfit.push(mir::Statement::If {
                condition: mir::Expression::Binary(mir::Binary::Equal, Type::Int, asked, number(1)),
                then: vec![each],
                otherwise: Vec::new(),
            });
        }
        unfit.extend([refused(given), mir::Statement::Return(Some(mir::Expression::Null(kind)))]);
        body.extend([
            mir::Statement::If {
                condition: collection_test(&any, mir::Expression::Local(given), listed, problems)?,
                then: Vec::new(),
                otherwise: unfit,
            },
            mir::Statement::Set(result, mir::Expression::Table { key: key_kind, values: element, entries: Vec::new() }),
            mir::Statement::Set(keys, mir::Expression::Keys(read(listed), key_kind, None)),
            mir::Statement::Set(values, mir::Expression::Values(read(listed), Type::Mixed, None)),
            mir::Statement::Set(index, mir::Expression::Int(0)),
            each,
            mir::Statement::Return(Some(mir::Expression::Local(result))),
        ]);
        let problem = Type::Table { text: true, values: mir::Element::Counted };
        let listed_keys = Type::List(key.kind().element());
        let listed_values = Type::List(mir::Element::Mixed);
        let locals =
            vec![Type::Mixed, any.kind(), problem, kind, Type::Int, listed_keys, listed_values, Type::Mixed, Type::Mixed];

        Some(self.written("map", 1, locals, kind, body))
    }

    /// As [`Tables::collection_taken`], for a type no value of plain PHP is read into: every value throws the
    /// `TypeError` `told` says, but for the `null` of a `T?`.
    pub(super) fn refused_taken(&self, taken: &Concrete, told: &[u8]) -> mir::FunctionId {
        let value = || Box::new(mir::Expression::Local(mir::Local(0)));
        let kind = taken.kind();
        let mut body = Vec::new();
        if matches!(taken, Concrete::Nullable(_)) {
            body.push(mir::Statement::If {
                condition: mir::Expression::IsNull(value()),
                then: vec![mir::Statement::Return(Some(mir::Expression::Null(kind)))],
                otherwise: Vec::new(),
            });
        }
        // No value passes the mask of no type, so this throws.
        body.push(mir::Statement::Evaluate(mir::Expression::Checked(0, value(), told.to_vec(), Vec::new())));
        body.push(mir::Statement::Return(Some(mir::Expression::Null(kind))));

        self.written("refused", 1, vec![Type::Mixed], kind, body)
    }

    /// As [`Tables::collection_taken`], for a tuple, which plain PHP gives as a list of its elements, or null where
    /// `nullable` takes it.
    fn tuple_taken(
        &self,
        taken: &Concrete,
        elements: &[Concrete],
        nullable: bool,
        told: &[u8],
    ) -> Option<mir::FunctionId> {
        let kind = taken.kind();
        let [value, listed, problems] = [0, 1, 2].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let test = mir::Expression::Parsed(b"La".to_vec(), read(value), listed, problems);
        let count = mir::Expression::Binary(
            mir::Binary::Equal,
            Type::Int,
            Box::new(mir::Expression::Count(read(listed))),
            Box::new(mir::Expression::Int(i64::try_from(elements.len()).ok()?)),
        );
        let fits = mir::Expression::And(Box::new(test), Box::new(count));
        let values = (0..)
            .zip(elements)
            .map(|(index, element)| {
                let entry = mir::Expression::Index(read(listed), Box::new(mir::Expression::Int(index)), Type::Mixed);

                self.given_as(element, element.kind(), entry, told)
            })
            .collect::<Option<Vec<_>>>()?;
        let class = self.add_class(b"tuple", elements.iter().map(Concrete::kind).collect(), None);
        let values = values.into_iter().enumerate().collect();
        let made = mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, values);
        let mut body = Vec::new();
        if nullable {
            body.push(mir::Statement::If {
                condition: mir::Expression::IsNull(read(value)),
                then: vec![mir::Statement::Return(Some(mir::Expression::Null(kind)))],
                otherwise: Vec::new(),
            });
        }
        body.push(mir::Statement::If {
            condition: fits,
            then: vec![mir::Statement::Return(Some(made))],
            otherwise: Vec::new(),
        });
        // No value passes the mask of no type, so this throws.
        body.push(mir::Statement::Evaluate(mir::Expression::Checked(0, read(value), told.to_vec(), Vec::new())));
        body.push(mir::Statement::Return(Some(mir::Expression::Null(kind))));
        let any = Type::List(mir::Element::Mixed);
        let problem = Type::Table { text: true, values: mir::Element::Counted };

        Some(self.written("tuple", 1, vec![Type::Mixed, any, problem], kind, body))
    }

    /// The lambda of the function type `taken` that calls the closure of plain PHP in local 0, and checks what it
    /// gives. None where the type gives an `Async`, which no closure of plain PHP does.
    fn closure_taken(&self, taken: &Concrete) -> Option<mir::Expression> {
        let Concrete::Function(returns, parameters, _) = taken else {
            return None;
        };
        let returns = returns.as_deref();
        if returns.is_some_and(|found| found.kind() == Type::Async) {
            return None;
        }
        let number = self.number_function();
        let value = type_text(&self.templates, &self.interfaces, taken);
        let class = self.add_valued_class(b"lambda", vec![Type::Mixed], Some(number), value);
        let mut locals = vec![Type::Object];
        let field = mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(0))), class, 0);
        let mut passed = vec![field];
        for parameter in parameters {
            let kind = parameter.kind();
            let value = mir::Expression::Local(mir::Local(locals.len()));
            passed.push(match kind {
                // A collection goes in as the array PHP reads it as.
                Type::List(_) | Type::Table { .. } => {
                    mir::Expression::Collected(shape_of_held(any_shape(parameter)?, kind), Box::new(value))
                }
                Type::Function(_) => mir::Expression::Boxed(Type::Object, Box::new(value)),
                _ => values::boxed(kind, value),
            });
            locals.push(kind);
        }
        let count = locals.len();
        let called = mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed);
        let kind = returns.map(Concrete::kind);
        let body = match returns.zip(kind) {
            None => vec![mir::Statement::Evaluate(called), mir::Statement::Return(None)],
            Some((_, Type::Mixed)) => vec![mir::Statement::Return(Some(called))],
            Some((found, kind)) => {
                let held = mir::Local(locals.len());
                locals.push(Type::Mixed);
                let read = mir::Expression::Local(held);
                let shown = type_text(&self.templates, &self.interfaces, found)?;
                let told = [b"lambda(): Return value must be of type ".as_slice(), &shown, b", \0 returned"].concat();
                let given = self.given_as(found, kind, read, &told)?;
                vec![mir::Statement::Set(held, called), mir::Statement::Return(Some(given))]
            }
        };
        self.write_function(
            number,
            mir::Function {
                name: b"lambda".to_vec(),
                parameters: count,
                locals,
                returns: kind,
                asynchronous: false,
                yields: None,
                body,
            },
        );
        let held = vec![(0, mir::Expression::Local(mir::Local(0)))];

        Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, held))
    }

    /// The value of any type `read` as the type `found`, of the kind, which throws the `TypeError` `told` says where it
    /// is not of it.
    fn given_as(&self, found: &Concrete, kind: Type, read: mir::Expression, told: &[u8]) -> Option<mir::Expression> {
        let value = || Box::new(read.clone());
        let thrown = mir::Expression::Exception(mir::Exception::Type, Box::new(mir::Expression::Text(told.to_vec())));
        let thrown = Box::new(mir::Expression::Throw(Box::new(thrown), kind));
        if matches!(found, Concrete::Nullable(held) if matches!(**held, Concrete::Object(_)))
            || matches!(found, Concrete::Object(_))
        {
            let nullable = matches!(found, Concrete::Nullable(_));
            let object = match found {
                Concrete::Nullable(held) => held,
                other => other,
            };
            let classes = self.accepted_by(object)?;
            let shown = type_text(&self.templates, &self.interfaces, found)?;
            let instance = mir::Expression::Instance(value(), classes, shown, told.to_vec());
            if !nullable {
                return Some(instance);
            }
            let null = Box::new(mir::Expression::Null(Type::Object));

            return Some(mir::Expression::Conditional(
                Box::new(mir::Expression::IsNull(value())),
                null,
                Box::new(instance),
            ));
        }
        if matches!(kind, Type::List(_) | Type::Table { .. } | Type::Function(_)) || matches!(found, Concrete::Tuple(_))
        {
            return Some(mir::Expression::Call(self.collection_taken(found, told)?, vec![read]));
        }
        if kind == Type::Mixed {
            return Some(read);
        }
        if !matches!(kind, Type::Bool | Type::Int | Type::Float | Type::Text) {
            return None;
        }
        // PHP's own check of a value against no type throws the `TypeError` a `catch` of plain PHP takes, so the
        // exception after it, which gives the expression its type, is never thrown.
        let refused = mir::Expression::Checked(0, value(), told.to_vec(), Vec::new());
        let mut otherwise = Box::new(mir::Expression::Then(Box::new(refused), thrown));
        if matches!(found, Concrete::Nullable(_)) {
            let null = Box::new(mir::Expression::Null(kind));
            otherwise =
                Box::new(mir::Expression::Conditional(Box::new(mir::Expression::IsNull(value())), null, otherwise));
        }
        // PHP gives an `int` where a `float` is declared.
        if kind == Type::Float {
            let whole = mir::Expression::IntToFloat(Box::new(mir::Expression::Unboxed(Type::Int, value())));
            let test = mir::Expression::IsKind(Type::Int, value());
            otherwise = Box::new(mir::Expression::Conditional(Box::new(test), Box::new(whole), otherwise));
        }
        let test = mir::Expression::IsKind(kind, value());
        let given = mir::Expression::Unboxed(kind, value());

        Some(mir::Expression::Conditional(Box::new(test), Box::new(given), otherwise))
    }

    /// As [`Tables::collection_taken`], for a `List` of objects, each of which is checked to be of its class.
    fn objects_taken(&self, found: &Concrete, told: &[u8]) -> Option<mir::FunctionId> {
        let Concrete::List(element) = found else {
            return None;
        };
        let classes = self.accepted_by(element)?;
        let shown = type_text(&self.templates, &self.interfaces, element).unwrap_or_default();
        let kind = found.kind();
        let Type::List(held) = kind else {
            return None;
        };
        let [value, listed, problems, result, index] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let any = Type::List(mir::Element::Mixed);
        let test = mir::Expression::Parsed(b"La".to_vec(), read(value), listed, problems);
        let refused = mir::Expression::Checked(NULL, read(value), told.to_vec(), Vec::new());
        let entry = mir::Expression::Index(read(listed), read(index), Type::Mixed);
        let object = mir::Expression::Instance(Box::new(entry), classes, shown, told.to_vec());
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let count = Box::new(mir::Expression::Count(read(listed)));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![mir::Statement::Append(mir::Place::Local(result), object)],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let body = vec![
            mir::Statement::If {
                condition: mir::Expression::Unary(mir::Unary::Not, Box::new(test)),
                then: vec![
                    mir::Statement::Evaluate(refused),
                    mir::Statement::Return(Some(mir::Expression::Null(kind))),
                ],
                otherwise: Vec::new(),
            },
            mir::Statement::Set(index, mir::Expression::Int(0)),
            mir::Statement::Set(result, mir::Expression::List(held, Vec::new())),
            each,
            mir::Statement::Return(Some(*read(result))),
        ];
        let problem = Type::Table { text: true, values: mir::Element::Counted };
        let locals = vec![Type::Mixed, any, problem, kind, Type::Int];

        Some(self.written("objects", 1, locals, kind, body))
    }

    /// The function that tells whether a value of any type is a `List` of objects of the element `found` names. None
    /// for any other type.
    fn objects_fit(&self, found: &Concrete) -> Option<mir::FunctionId> {
        let Concrete::List(element) = found else {
            return None;
        };
        let classes = self.accepted_by(element)?;
        let [value, listed, problems, index] = [0, 1, 2, 3].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let any = Type::List(mir::Element::Mixed);
        let test = mir::Expression::Parsed(b"La".to_vec(), read(value), listed, problems);
        let entry = mir::Expression::Index(read(listed), read(index), Type::Mixed);
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(index), Box::new(mir::Expression::Int(1)));
        let count = Box::new(mir::Expression::Count(read(listed)));
        let refused = || vec![mir::Statement::Return(Some(mir::Expression::Bool(false)))];
        let not = |found| mir::Expression::Unary(mir::Unary::Not, Box::new(found));
        let each = mir::Statement::Loop {
            condition: mir::Expression::Binary(mir::Binary::Less, Type::Int, read(index), count),
            body: vec![mir::Statement::If {
                condition: not(mir::Expression::IsOf(classes, Box::new(entry))),
                then: refused(),
                otherwise: Vec::new(),
            }],
            step: vec![mir::Statement::Set(index, next)],
            test_first: true,
        };
        let body = vec![
            mir::Statement::If { condition: not(test), then: refused(), otherwise: Vec::new() },
            mir::Statement::Set(index, mir::Expression::Int(0)),
            each,
            mir::Statement::Return(Some(mir::Expression::Bool(true))),
        ];
        let problem = Type::Table { text: true, values: mir::Element::Counted };

        Some(self.written("fits", 1, vec![Type::Mixed, any, problem, Type::Int], Type::Bool, body))
    }
}

/// The mask of PHP's check that takes only `null`.
const NULL: u64 = 1;

/// Whether every value of `held` is one of `wanted`, for the types a class value of a collection holds.
fn within(held: &Concrete, wanted: &Concrete) -> bool {
    let any = |kind: &Concrete| match kind {
        Concrete::Nullable(taken) => matches!(**taken, Concrete::Value(Type::Mixed)),
        kind => *kind == Concrete::Value(Type::Mixed),
    };
    match (held, wanted) {
        (held, wanted) if held == wanted || any(wanted) => true,
        (Concrete::List(held), Concrete::List(wanted))
        | (Concrete::Set(held), Concrete::Set(wanted))
        | (Concrete::List(held) | Concrete::Set(held), Concrete::Iterable(wanted)) => within(held, wanted),
        (Concrete::Map(_, _), Concrete::Iterable(wanted)) => any(wanted),
        (Concrete::Map(key, value), Concrete::Map(wanted_key, wanted_value)) => {
            within(key, wanted_key) && within(value, wanted_value)
        }
        (held, Concrete::Nullable(taken)) => within(held, taken),
        _ => false,
    }
}

/// The shape of a collection held as `kind`. A native such as `preg_split` gives a `List` of `string`s or `false`, which
/// the checker types as any value.
fn shape_of_held(shape: Vec<u8>, kind: Type) -> Vec<u8> {
    match kind {
        Type::List(Element::Counted) if shape == b"a" => b"Ls".to_vec(),
        _ => shape,
    }
}

/// The shape `sharp_box` reads a collection by: a record's, and `o` for the objects a `List` or a `Map` holds.
pub(super) fn any_shape(kind: &Concrete) -> Option<Vec<u8>> {
    let (mut shape, held) = match kind {
        Concrete::Object(_) => return Some(b"o".to_vec()),
        Concrete::Value(Type::Mixed) => return Some(b"a".to_vec()),
        // A list of a `T?` holds each element as a value of any type.
        Concrete::List(element) if matches!(**element, Concrete::Nullable(_)) => return Some(b"La".to_vec()),
        Concrete::List(element) => (b"L".to_vec(), element),
        Concrete::Map(key, value) => {
            let mut shape = b"M".to_vec();
            match key.as_ref() {
                Concrete::Value(Type::Mixed) => shape.push(b'a'),
                key => shape.append(&mut shape_of(key)?),
            }

            (shape, value)
        }
        Concrete::Nullable(held) => (b"?".to_vec(), held),
        _ => return shape_of(kind),
    };
    shape.append(&mut any_shape(held)?);

    Some(shape)
}

/// Whether `kind` is a `List` or a `Map` of `int`s, `bool`s, `string`s and values of any type, keyed by `int`s or
/// `string`s, or a `Set` of `int`s or `string`s.
fn is_built_in(kind: &Concrete) -> bool {
    let built_in = |kind: &Concrete| matches!(kind, Concrete::Value(Type::Int | Type::Bool | Type::Text));
    let held = |kind: &Concrete| {
        built_in(kind)
            || matches!(kind, Concrete::Value(Type::Mixed))
            || matches!(kind, Concrete::List(_) | Concrete::Map(..)) && is_built_in(kind)
    };
    match kind {
        Concrete::List(element) => held(element),
        Concrete::Map(key, value) => built_in(key) && held(value),
        Concrete::Set(element) => matches!(**element, Concrete::Value(Type::Int | Type::Text)),
        _ => false,
    }
}
