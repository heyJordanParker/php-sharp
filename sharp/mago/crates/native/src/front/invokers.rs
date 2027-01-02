//! `Method.createDelegate<TFunction>()`, a function value that calls the method, and `createInvoker<TFunction>()`, one
//! that takes its arguments as one `List` of values of any type, spec section 25. What they refuse, they say as the
//! engine says it.

use mago_syntax::cst::Expression;
use mago_word::word;

use super::Body;
use super::Concrete;
use super::Declared;
use super::DeclaredMethod;
use super::Front;
use super::Instance;
use super::Tables;
use super::Unsupported;
use super::bound;
use super::inheritance;
use super::members::Member;
use super::members::classes;
use super::members::listed as listed_members;
use super::members::thrown;
use super::methods::Method;
use super::methods::listed;
use super::reflect::by_text;
use super::setter;
use super::type_of::type_text;
use crate::mir;
use crate::mir::Element;
use crate::mir::Exception;
use crate::mir::Type;

const METHOD: &[u8] = b"sharp\\method";

/// The function type `createDelegate` or `createInvoker` was asked for.
struct Wanted {
    /// Whether it takes the method's arguments as one list, as `createInvoker` does.
    spreads: bool,
    kind: Type,
    returns: Option<Concrete>,
    parameters: Vec<Concrete>,
    effects: Vec<Vec<u8>>,
    text: String,
}

fn dotted(name: &[u8]) -> String {
    String::from_utf8_lossy(name).replace('\\', ".")
}

fn backslashed(name: &[u8]) -> String {
    String::from_utf8_lossy(name).replace('.', "\\")
}

fn said(words: impl Into<Vec<u8>>) -> mir::Expression {
    mir::Expression::Text(words.into())
}

fn refused(exception: Exception, parts: Vec<mir::Expression>, gives: Type) -> mir::Expression {
    let message = Box::new(mir::Expression::Join(parts));

    mir::Expression::Throw(Box::new(mir::Expression::Exception(exception, message)), gives)
}

fn when(test: mir::Expression, then: mir::Expression, otherwise: mir::Expression) -> mir::Expression {
    mir::Expression::Conditional(Box::new(test), Box::new(then), Box::new(otherwise))
}

impl Wanted {
    /// The call that asks for it, as a message names it.
    fn member(&self) -> &'static str {
        if self.spreads { "createInvoker" } else { "createDelegate" }
    }
}

impl<'program> Front<'program, '_> {
    /// What `Internal.createDelegate`, or `createInvoker` when it `spreads`, gives for the method `name` of the class
    /// value `read_on`, with the type arguments `types`.
    pub(super) fn invoker(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        read_on: &Expression<'program>,
        name: &Expression<'program>,
        types: &Expression<'program>,
        spreads: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let found = body.arguments.iter().find(|(parameter, _)| parameter == b"TFunction").map(|(_, found)| found);
        let found = found.cloned();
        let values = vec![self.expression(body, read_on)?, self.expression(body, name)?, self.expression(body, types)?];

        self.invoked(body, expression, found, values, None, spreads)
    }

    /// `Class.name` read as a value: the invoker of the static method `name` of `instance`, of the type the read has,
    /// or none where it is no static method.
    pub(super) fn static_reference(
        &self,
        body: &Body<'_>,
        expression: &Expression<'program>,
        instance: &Instance,
        name: &[u8],
        awaited: bool,
    ) -> Option<mir::Expression> {
        let tables = body.tables;
        let methods = listed(tables, instance)?;
        let (_, method) = methods.iter().find(|(_, method)| method.name == name && method.is_static())?;
        let wanted = self.wanted_by(body, expression, awaited)?;
        let made = self.invoker_of(tables, instance, method, &wanted, self.declared_here(tables).map(Vec::as_slice))?;
        if let mir::Expression::Initialize(_, class, _) = &made {
            self.defaulting(tables, instance, method, wanted, *class)?;
        }

        Some(made)
    }

    /// `object.name` read as a value: a function that calls the method `name` on what `object` gives as it is read, of
    /// the type the read has, or none where it names no method of a class of the program.
    pub(super) fn method_reference(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        object: &Expression<'program>,
        name: &[u8],
        awaited: bool,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let made = self.class_of(body, object).and_then(|instance| {
            let receiver = Concrete::Object(instance.clone());

            self.bound_method(body, expression, &instance, receiver, name, awaited)
        });
        let Some((class, place)) = made else {
            return Ok(None);
        };
        let receiver = vec![(place, self.expression(body, object)?)];

        Ok(Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, receiver)))
    }

    /// The class of the values of the method `name` of `instance`, and the place of the receiver in them.
    fn bound_method(
        &self,
        body: &Body<'_>,
        expression: &Expression<'program>,
        instance: &Instance,
        receiver: Concrete,
        name: &[u8],
        awaited: bool,
    ) -> Option<(mir::ClassId, usize)> {
        let tables = body.tables;
        if !instance.arguments.is_empty() {
            return None;
        }
        let methods = listed(tables, instance)?;
        let (_, method) = methods.iter().find(|(_, method)| method.name == name && !method.is_static())?;
        let (_, declared) = declared_in(tables, instance, name)?;
        if declared.yields || declared.when_used || !declared.type_parameters.is_empty() {
            return None;
        }
        let mut wanted = self.wanted_by(body, expression, awaited)?;
        wanted.parameters.insert(0, receiver);
        let optional = if declared.variadic {
            0
        } else {
            method.parameters.iter().rev().take_while(|held| held.default.is_some()).count()
        };
        let number = tables.number_function();
        let class = tables.add_class(b"lambda", vec![Type::Object], Some(number));
        let mut shorter = Vec::new();
        for left_out in 0..=optional.min(wanted.parameters.len() - 1) {
            if left_out > 0 {
                wanted.parameters.pop();
            }
            let before = self.overriding(tables, instance, method, &wanted, &[])?;
            let function = self.invoker_function(tables, instance, method, &wanted, &[], before)?;
            let taken = &wanted.parameters[1..];
            let held = mir::Expression::Local(mir::Local(0));
            let mut values = vec![held.clone(), mir::Expression::Field(Box::new(held), class, 0)];
            values.extend((1..=taken.len()).map(|local| mir::Expression::Local(mir::Local(local))));
            let call = mir::Expression::Call(function, values);
            let gives = wanted.returns.as_ref().map(Concrete::kind);
            let written = mir::Function {
                name: b"lambda".to_vec(),
                parameters: taken.len() + 1,
                locals: std::iter::once(Type::Object).chain(taken.iter().map(Concrete::kind)).collect(),
                returns: gives,
                asynchronous: false,
                yields: None,
                body: vec![match gives {
                    Some(_) => mir::Statement::Return(Some(call)),
                    None => mir::Statement::Evaluate(call),
                }],
            };
            if left_out == 0 {
                tables.write_function(number, written);
            } else {
                let number = tables.number_function();
                tables.write_function(number, written);
                shorter.push(number);
            }
        }
        tables.answer_shorter(class, shorter);

        Some((class, 0))
    }

    /// The function type `expression` has, whose value a place that reads an `Async` of it takes as one when `awaited`.
    fn wanted_by(&self, body: &Body<'_>, expression: &Expression<'program>, awaited: bool) -> Option<Wanted> {
        let tables = body.tables;
        let found = self.concrete(self.checked.types().expression_type(expression), body.arguments)?;
        // A method read where its value is an `Async` of it takes its response as one.
        let found = match found {
            Concrete::Function(Some(returns), parameters, effects) if awaited && returns.kind() != Type::Async => {
                Concrete::Function(Some(Box::new(Concrete::Async(Some(returns)))), parameters, effects)
            }
            found => found,
        };
        let Concrete::Function(returns, parameters, effects) = &found else {
            return None;
        };

        Some(Wanted {
            spreads: false,
            kind: found.kind(),
            returns: returns.as_deref().cloned(),
            parameters: parameters.clone(),
            effects: effects.clone(),
            text: dotted(&type_text(&tables.templates, &tables.interfaces, &found)?),
        })
    }

    /// Gives `class`, the value of `method`, a function for each count of trailing arguments a call of it may leave
    /// out, at that count's slot, which takes the rest and runs each default the declaration writes, spec section 27.
    fn defaulting(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        mut wanted: Wanted,
        class: mir::ClassId,
    ) -> Option<()> {
        let (_, declared) = declared_in(tables, instance, &method.name)?;
        let optional = method.parameters.iter().rev().take_while(|held| held.default.is_some()).count();
        if !declared.type_parameters.is_empty() || declared.variadic {
            return Some(());
        }
        let mut shorter = Vec::new();
        for _ in 0..optional.min(wanted.parameters.len()) {
            wanted.parameters.pop();
            shorter.push(self.invoker_function(tables, instance, method, &wanted, &[], Vec::new())?);
        }
        tables.answer_shorter(class, shorter);

        Some(())
    }

    /// `method.createDelegate<TFunction>()` or `createInvoker` written in the app, whose class reaches the methods a call
    /// of its own would: what the `Method` gives of the fields of `method`, to the class the file declares.
    pub(super) fn invoker_of_app(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        method: &Expression<'program>,
        spreads: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let found = self
            .checked
            .types()
            .inferred_type_arguments(expression)
            .and_then(<[_]>::first)
            .and_then(|found| self.concrete(found, body.arguments));
        let tables = body.tables;
        let instance = Instance { class: METHOD.to_vec(), arguments: Vec::new() };
        let (Some(info), Some(caller)) = (self.info(tables, &instance), self.declared_here(tables)) else {
            return self.refuse(expression, "This call through a `Method`");
        };
        let fields = [b"readOn".as_slice(), b"name", b"typeArguments"].map(|field| info.fields.get(field).copied());
        let [Some(read_on), Some(name), Some(types)] = fields else {
            return self.refuse(expression, "This call through a `Method`");
        };
        let held = body.temporary(Type::Object);
        let object = self.expression(body, method)?;
        let field = |index| {
            let held = Box::new(mir::Expression::Local(held));

            mir::Expression::Field(held, info.id, index)
        };
        let values = vec![field(read_on.0), field(name.0), field(types.0)];
        let made = self.invoked(body, expression, found, values, Some(caller), spreads)?;

        let made = mir::Expression::Around(vec![mir::Statement::Set(held, object)], Box::new(made), Vec::new());

        Ok(self.at(expression, made))
    }

    /// The class the file being lowered declares, which reaches what a use written here reaches.
    pub(super) fn declared_here<'tables>(&self, tables: &'tables Tables) -> Option<&'tables Vec<u8>> {
        let file = self.checked.file().name.as_ref();

        tables
            .templates
            .values()
            .chain(tables.interfaces.values())
            .filter(|class| class.file.as_slice() == file)
            .map(|class| &class.key)
            .min_by_key(|key| key.len())
    }

    /// The invoker of the function type `found` for the method `values` name by the class value it is read on, its name
    /// and the count of its type arguments, as `caller` reaches it, or every class of the app without one.
    fn invoked(
        &self,
        body: &Body<'_>,
        expression: &Expression<'program>,
        found: Option<Concrete>,
        values: Vec<mir::Expression>,
        caller: Option<&[u8]>,
        spreads: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let tables = body.tables;
        let wanted = found.as_ref().and_then(|found| {
            let Concrete::Function(returns, parameters, effects) = found else {
                return None;
            };

            Some(Wanted {
                spreads,
                kind: found.kind(),
                returns: returns.as_deref().cloned(),
                parameters: parameters.clone(),
                effects: effects.clone(),
                text: dotted(&type_text(&tables.templates, &tables.interfaces, found)?),
            })
        });
        let Some(wanted) = wanted else {
            return self.refuse(expression, "A function value of a method of this type");
        };
        let member = wanted.member();
        let what = format!("{member} {} {}", wanted.text, String::from_utf8_lossy(caller.unwrap_or_default()));
        let function = match tables.reflection(&what) {
            Some(function) => function,
            None => self.invokers(tables, what, &wanted, caller),
        };

        Ok(mir::Expression::Call(function, values))
    }

    /// The function that gives the invoker of the type `wanted` of a method by the class value it is read on, its name
    /// and the count of its type arguments.
    fn invokers(&self, tables: &Tables, what: String, wanted: &Wanted, caller: Option<&[u8]>) -> mir::FunctionId {
        let [held, name, types, key] = [0, 1, 2, 3].map(mir::Local);
        let message = format!("`{}` of this method is not compiled yet.", wanted.member());
        let unread = || thrown(&message, wanted.kind);
        let mut arms = Vec::new();
        for (instance, text) in classes(tables) {
            let Some(methods) = listed(tables, &instance) else {
                continue;
            };
            let values = methods.into_iter().map(|(_, method)| {
                let invoker = self.invoker_of(tables, &instance, method, wanted, caller).unwrap_or_else(unread);

                (method.name.clone(), invoker)
            });
            let mut values: Vec<(Vec<u8>, mir::Expression)> = values.collect();
            for (declaring, member) in listed_members(tables, &instance).into_iter().flat_map(|(members, _)| members) {
                for set in [false, true] {
                    let accessor = self.accessor_invoker(tables, declaring, member, set, wanted);
                    let hook = [b"$".as_slice(), &member.name, if set { b"::set" } else { b"::get" }].concat();
                    values.extend(accessor.map(|invoker| (hook, invoker)));
                }
            }
            arms.push((text, by_text(values, name, &unread())));
        }
        let found = by_text(arms, held, &unread());
        let locals = vec![Type::Text, Type::Text, Type::List(Element::Counted), Type::Text];
        let comma = mir::Expression::Text(b",".to_vec());
        let joined = vec![comma, mir::Expression::Local(types)];
        let body = vec![
            mir::Statement::Set(key, mir::Expression::Runtime("sharp_implode", Type::Text, joined)),
            mir::Statement::Return(Some(found)),
        ];
        let function = tables.written(wanted.member(), 3, locals, wanted.kind, body);
        tables.keep_reflection(what, function);

        function
    }

    /// The invoker of the type `wanted` of the `get`, or the `set`, of the property `member` of the class `declaring`,
    /// which takes the receiver, for one that is not static, and the arguments as one list.
    fn accessor_invoker(
        &self,
        tables: &Tables,
        declaring: &[u8],
        member: &Member,
        set: bool,
        wanted: &Wanted,
    ) -> Option<mir::Expression> {
        let runs = member.accessors?[usize::from(set)];
        let writes = if set { member.writer? } else { member.visibility };
        if !wanted.spreads || !runs || !matches!(writes, b"Public" | b"Internal") {
            return None;
        }
        let owner = Instance { class: declaring.to_vec(), arguments: Vec::new() };
        let class = tables.templates.get(declaring)?;
        let kind = member.written.as_ref()?.with(&[])?;
        let own = kind.kind();
        let text = |found: &Concrete| type_text(&tables.templates, &tables.interfaces, found);
        let mut passed = wanted.parameters.as_slice();
        let mut receiver = None;
        if !member.is_static {
            let (given, rest) = passed.split_first()?;
            let fits = match given {
                Concrete::Object(held) if tables.templates.contains_key(&held.class) => {
                    inheritance::is_a(&tables.templates, declaring, &held.class)
                        || inheritance::is_a(&tables.templates, &held.class, declaring)
                }
                _ => text(given)? == b"Object",
            };
            if !fits {
                return None;
            }
            receiver = Some(mir::Local(1));
            passed = rest;
        }
        if !matches!(passed, [list] if text(list).is_some_and(|list| list == b"List<Any?>")) {
            return None;
        }
        let returned = match (set, wanted.returns.as_ref()) {
            (true, None) => None,
            (false, Some(taken)) if *taken == kind || is_any(taken) => Some(taken.kind()),
            _ => return None,
        };
        if returned.is_some_and(|gives| gives != own && gives != Type::Mixed) || own.is_maybe() {
            return None;
        }
        let kind_given = returned.unwrap_or(Type::Mixed);
        let list_local = mir::Local(1 + usize::from(receiver.is_some()));
        let count = || mir::Expression::Count(Box::new(mir::Expression::Local(list_local)));
        let int = |value: i64| mir::Expression::Int(value);
        let name = format!(
            "`{}.${}::{}`",
            dotted(&class.name),
            String::from_utf8_lossy(&member.name),
            if set { "set" } else { "get" }
        );
        let most = i64::from(set);
        let plural = if set { "" } else { "s" };
        let many = vec![
            said(format!("{name} takes at most {most} argument{plural}, and was given ")),
            mir::Expression::IntToText(Box::new(count())),
            said("."),
        ];
        let mut locals = vec![Type::Object];
        locals.extend(receiver.map(|_| Type::Object));
        locals.push(Type::List(Element::Mixed));
        let taken_by_function = locals.len();
        let mut checks = Vec::new();
        if let Some(receiver) = receiver {
            checks.push(self.receiver_check(tables, &owner, &name, receiver)?);
        }
        let over = mir::Expression::Binary(mir::Binary::Greater, Type::Int, Box::new(count()), Box::new(int(most)));
        checks.push((over, Exception::ArgumentCount, many));
        let storage = || {
            let info = self.info(tables, &owner)?;
            if member.is_static {
                let statics = info.statics.as_ref()?;
                let (index, _) = statics.fields.get(&member.name).copied()?;

                Some((mir::Expression::Call(statics.function, Vec::new()), statics.class, index))
            } else {
                let (index, _) = info.fields.get(&member.name).copied()?;

                Some((mir::Expression::Local(receiver?), info.id, index))
            }
        };
        let mut statements = Vec::new();
        let mut values: Vec<mir::Expression> = receiver.map(mir::Expression::Local).into_iter().collect();
        let call = if set {
            let argument =
                mir::Expression::Index(Box::new(mir::Expression::Local(list_local)), Box::new(int(0)), Type::Mixed);
            let (holds, value) = self.taken(tables, &kind, &argument)?;
            let absent = mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(count()), Box::new(int(1)));
            let missing = vec![said(format!("{name} takes `value`, and was given no value for it."))];
            checks.push((absent, Exception::ArgumentCount, missing));
            let message = vec![
                said(format!(
                    "{}::${}::set(): Argument #1 ($value) must be of type {}, ",
                    backslashed(&class.name),
                    String::from_utf8_lossy(&member.name),
                    written_in_messages(tables, &kind)?
                )),
                self.value_name(tables, &argument),
                said(" given"),
            ];
            let present = mir::Expression::Binary(mir::Binary::Less, Type::Int, Box::new(int(0)), Box::new(count()));
            let wrong = mir::Expression::And(
                Box::new(present),
                Box::new(mir::Expression::Unary(mir::Unary::Not, Box::new(holds))),
            );
            checks.push((wrong, Exception::Type, message));
            values.push(value.clone());
            match self.accessor(tables, &owner, &setter(&member.name)) {
                Some((set, ..)) => set.call(values),
                None => {
                    let (object, class, index) = storage()?;

                    mir::Expression::SetField(Box::new(object), class, index, Box::new(value))
                }
            }
        } else {
            match self.accessor(tables, &owner, &member.name) {
                Some((get, ..)) => get.call(values),
                None => {
                    let (object, class, index) = storage()?;

                    mir::Expression::Field(Box::new(object), class, index)
                }
            }
        };
        statements.extend(checks.into_iter().map(|(condition, exception, message)| mir::Statement::If {
            condition,
            then: vec![mir::Statement::Evaluate(refused(exception, message, kind_given))],
            otherwise: Vec::new(),
        }));
        statements.push(match returned {
            None => mir::Statement::Evaluate(call),
            Some(gives) if gives == own => mir::Statement::Return(Some(call)),
            Some(_) => mir::Statement::Return(Some(mir::Expression::Boxed(own, Box::new(call)))),
        });
        let function = written_invoker(tables, taken_by_function, locals, returned, false, statements);
        let class = tables.add_class(b"lambda", Vec::new(), Some(function));

        Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, Vec::new()))
    }

    /// The invoker of the type `wanted` of `method` of the class of `instance`, or what refuses it, or none for one
    /// that is not compiled.
    fn invoker_of(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        caller: Option<&[u8]>,
    ) -> Option<mir::Expression> {
        let (class, declared) = declared_in(tables, instance, &method.name)?;
        if !instance.arguments.is_empty() {
            return None;
        }
        if let Some(caller) = caller {
            if !method.reached_from(&tables.templates, &class.key, caller) {
                let from = backslashed(&tables.templates.get(caller)?.name);
                let owner = backslashed(&class.name);
                let member = String::from_utf8_lossy(&method.name).into_owned();
                let visibility = String::from_utf8_lossy(method.visibility).to_lowercase();
                let call = format!("Call to {visibility} method {owner}::{member}()");
                let (exception, message) = if method.visibility == b"Internal" {
                    let namespace = owner.rsplit_once('\\').map_or("", |(namespace, _)| namespace);
                    let message = format!("{call} from {from}, outside namespace {namespace}");

                    (Exception::InvalidOperation, message)
                } else {
                    (Exception::Error, format!("{call} from scope {from}"))
                };

                return Some(refused(exception, vec![said(message)], wanted.kind));
            }
        } else if !method.reached(&class.name) {
            return None;
        }
        let name = named(class, &method.name);
        let refuse = |reason: String| {
            let message = vec![said(format!("{name} {reason}"))];

            Some(refused(Exception::Argument, message, wanted.kind))
        };
        if !declared.type_parameters.is_empty() {
            let none = refuse("is generic, and was given no type arguments: call makeGenericMethod first.".to_owned())?;
            let list = Box::new(mir::Expression::Local(mir::Local(2)));
            let count = Box::new(mir::Expression::Count(list));
            let zero = Box::new(mir::Expression::Int(0));
            let empty = mir::Expression::Binary(mir::Binary::Equal, Type::Int, count, zero);
            let message = format!("`{}` of a generic method is not compiled yet.", wanted.member());
            let unread = thrown(&message, wanted.kind);
            let mut arms = Vec::new();
            for types in self.type_arguments(tables, declared) {
                let texts = types.iter().map(|found| type_text(&tables.templates, &tables.interfaces, found));
                let Some(texts) = texts.collect::<Option<Vec<_>>>() else {
                    continue;
                };
                let made = self.invoker_given(tables, instance, method, wanted, &types);
                arms.push((texts.join(&b","[..]), made.unwrap_or_else(|| unread.clone())));
            }

            return Some(when(empty, none, by_text(arms, mir::Local(3), &unread)));
        }

        self.invoker_given(tables, instance, method, wanted, &[])
    }

    /// The invoker of `method` given the type arguments `types`, which is none for a method that is not generic.
    fn invoker_given(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        types: &[Concrete],
    ) -> Option<mir::Expression> {
        let (_, declared) = declared_in(tables, instance, &method.name)?;
        let type_arguments = bound(&declared.type_parameters, types)?;
        let name = named(declared_in(tables, instance, &method.name)?.0, &method.name);
        let refuse = |reason: String| {
            let message = vec![said(format!("{name} {reason}"))];

            Some(refused(Exception::Argument, message, wanted.kind))
        };
        if declared.yields || declared.when_used {
            return None;
        }

        let text = |found: &Concrete| type_text(&tables.templates, &tables.interfaces, found);
        let mut passed = wanted.parameters.as_slice();
        if !declared.is_static {
            let own = format!(
                "takes a receiver of `{}` first, and `{}`",
                dotted(&tables.templates.get(&instance.class)?.name),
                wanted.text
            );
            let Some((receiver, rest)) = passed.split_first() else {
                return refuse(format!("{own} passes nothing."));
            };
            let fits = match receiver {
                Concrete::Object(given) if tables.templates.contains_key(&given.class) => {
                    inheritance::is_a(&tables.templates, &instance.class, &given.class)
                        || inheritance::is_a(&tables.templates, &given.class, &instance.class)
                }
                _ => text(receiver)? == b"Object",
            };
            if !fits {
                return refuse(format!("{own} passes `{}`.", dotted(&text(receiver)?)));
            }
            passed = rest;
        }
        if wanted.spreads {
            if !matches!(passed, [list] if text(list).is_some_and(|list| list == b"List<Any?>")) {
                let after = if declared.is_static { "" } else { " after its receiver" };

                return refuse(format!(
                    "takes its arguments as one `List<Any?>`{after}, and `{}` doesn't.",
                    wanted.text
                ));
            }
        } else {
            let optional = method.parameters.iter().rev().take_while(|held| held.default.is_some()).count();
            let variadic = usize::from(declared.variadic);
            let required = method.parameters.len().saturating_sub(optional + variadic);
            if passed.len() < required {
                let plural = if required == 1 { "" } else { "s" };
                let count = passed.len();

                return refuse(format!("takes {required} argument{plural}, and `{}` passes {count}.", wanted.text));
            }
            for (position, given) in passed.iter().enumerate() {
                let at = position.min(declared.parameters.len().saturating_sub(1));
                if position >= declared.parameters.len() && !declared.variadic {
                    break;
                }
                let mut taken = declared.parameters.get(at)?.with(&type_arguments)?;
                if declared.variadic && at + 1 == declared.parameters.len() {
                    let Concrete::List(element) = taken else {
                        return None;
                    };
                    taken = *element;
                }
                if !within(tables, given, &taken)? {
                    return refuse(format!(
                        "takes `{}` as `{}`, and `{}` passes `{}`.",
                        dotted(&text(&taken)?),
                        String::from_utf8_lossy(&method.parameters.get(at)?.name),
                        wanted.text,
                        dotted(&text(given)?),
                    ));
                }
            }
        }

        let returns = match &declared.returns {
            Some(written) => Some(written.with(&type_arguments)?),
            None => None,
        };
        let fits = match (&returns, &wanted.returns) {
            (_, None) => true,
            (Some(Concrete::Object(own)), Some(Concrete::Object(taken))) if taken.arguments.is_empty() => {
                inheritance::is_a(&tables.templates, &own.class, &taken.class)
            }
            // A method that gives its value runs as an `async` one where an `Async` of it is read.
            (Some(own), Some(Concrete::Async(Some(taken)))) if own == taken.as_ref() => true,
            (Some(own), Some(taken)) => own == taken || is_any(taken),
            (None, Some(taken)) => is_any(taken),
        };
        if !fits {
            let built_in = |found: Option<&Concrete>| {
                matches!(found, None | Some(Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text)))
            };
            if !built_in(returns.as_ref()) || !built_in(wanted.returns.as_ref()) {
                return None;
            }
            let spelled = |found: Option<&Concrete>| match found {
                Some(found) => text(found).map(|found| dotted(&found)),
                None => Some("void".to_owned()),
            };

            return refuse(format!(
                "returns `{}`, and `{}` returns `{}`.",
                spelled(returns.as_ref())?,
                wanted.text,
                spelled(wanted.returns.as_ref())?,
            ));
        }
        if let Some(reason) = self.effects_refusal(method, wanted) {
            return refuse(reason);
        }

        let before = self.overriding(tables, instance, method, wanted, types)?;
        let function = self.invoker_function(tables, instance, method, wanted, types, before)?;
        let class = tables.add_class(b"lambda", Vec::new(), Some(function));

        Some(mir::Expression::Initialize(Box::new(mir::Expression::Allocate(class)), class, Vec::new()))
    }

    /// Why the effects of `method` don't fit `wanted`, spec section 29.
    fn effects_refusal(&self, method: &Method, wanted: &Wanted) -> Option<String> {
        let listed: Vec<String> = wanted.effects.iter().map(|effect| format!("`{}`", dotted(effect))).collect();
        let allows =
            if listed.is_empty() { "allows none".to_owned() } else { format!("allows only {}", listed.join(", ")) };
        let Some(effects) = &method.effects else {
            return Some(format!("may have every effect, and `{}` {allows}.", wanted.text));
        };
        let class = |name: &[u8]| word(String::from_utf8_lossy(name).as_ref());
        let allowed = |effect: &[u8]| {
            wanted.effects.iter().any(|held| {
                held.eq_ignore_ascii_case(effect) || self.codebase.is_instance_of(class(effect), class(held))
            })
        };
        let over = effects.iter().find(|effect| !allowed(effect))?;

        Some(format!("has the effect `{}`, and `{}` {allows}.", dotted(over), wanted.text))
    }

    /// The function an invoker runs: it takes the receiver, where the method has one, and the list, checks them, and
    /// calls the method of the receiver's class.
    fn invoker_function(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        types: &[Concrete],
        before: Vec<mir::Statement>,
    ) -> Option<mir::FunctionId> {
        let (class, declared) = declared_in(tables, instance, &method.name)?;
        let type_arguments = bound(&declared.type_parameters, types)?;
        let gives = wanted.returns.as_ref().map(Concrete::kind);
        // A `void` invoker's refusals are thrown where an `Any?` is written, which its statement drops.
        let kind = gives.unwrap_or(Type::Mixed);
        let receiver = (!declared.is_static).then_some(mir::Local(1));
        if !wanted.spreads {
            return self.delegate_function(tables, instance, method, wanted, types, before);
        }
        let list_local = mir::Local(1 + usize::from(receiver.is_some()));
        let count = || mir::Expression::Count(Box::new(mir::Expression::Local(list_local)));
        let int = |value: usize| mir::Expression::Int(i64::try_from(value).unwrap_or(i64::MAX));
        let compare =
            |operator, left, right| mir::Expression::Binary(operator, Type::Int, Box::new(left), Box::new(right));
        let negated = |test| mir::Expression::Unary(mir::Unary::Not, Box::new(test));
        let present = |position: usize| compare(mir::Binary::Less, int(position), count());
        let name = named(class, &method.name);
        let written_class = backslashed(&class.name);
        let called_by = String::from_utf8_lossy(&method.name).into_owned();

        let mut locals = vec![Type::Object];
        locals.extend(receiver.map(|_| Type::Object));
        locals.push(Type::List(Element::Mixed));
        let taken_by_function = locals.len();
        // A `...` parameter takes the rest of the list, as one list of its own.
        let mut gathered = Vec::new();
        let mut values = Vec::new();
        let mut missing = Vec::new();
        let mut wrong = Vec::new();
        for (position, (written, parameter)) in declared.parameters.iter().zip(&method.parameters).enumerate() {
            let taken = written.with(&type_arguments)?;
            let list = Box::new(mir::Expression::Local(list_local));
            if declared.variadic && position + 1 == declared.parameters.len() {
                let Concrete::List(element) = &taken else {
                    return None;
                };
                let rest = mir::Local(locals.len());
                locals.push(taken.kind());
                let at = mir::Local(locals.len());
                locals.push(Type::Int);
                let next = || mir::Expression::Local(at);
                let argument = mir::Expression::Index(list, Box::new(next()), Type::Mixed);
                let (holds, value) = self.taken(tables, element, &argument)?;
                let step = mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(next()), Box::new(int(1)));
                let type_named = written_in_messages(tables, element)?;
                let message = vec![
                    said(format!("{written_class}::{called_by}(): Argument #")),
                    mir::Expression::IntToText(Box::new(step.clone())),
                    said(format!(" must be of type {type_named}, ")),
                    self.value_name(tables, &argument),
                    said(" given"),
                ];
                let wrong_type = mir::Statement::If {
                    condition: negated(holds),
                    then: vec![mir::Statement::Evaluate(refused(Exception::Type, message, kind))],
                    otherwise: Vec::new(),
                };
                let Type::List(held) = taken.kind() else {
                    return None;
                };
                gathered = vec![
                    mir::Statement::Set(rest, mir::Expression::List(held, Vec::new())),
                    mir::Statement::Set(at, int(position)),
                    mir::Statement::Loop {
                        condition: compare(mir::Binary::Less, next(), count()),
                        body: vec![wrong_type, mir::Statement::Append(mir::Place::Local(rest), value)],
                        step: vec![mir::Statement::Set(at, step)],
                        test_first: true,
                    },
                ];
                values.push(mir::Expression::Local(rest));
                continue;
            }
            let argument = mir::Expression::Index(list, Box::new(int(position)), Type::Mixed);
            let (holds, value) = self.taken(tables, &taken, &argument)?;
            let spelled = String::from_utf8_lossy(&parameter.name).into_owned();
            let type_named = written_in_messages(tables, &taken)?;
            let start = format!(
                "{written_class}::{called_by}(): Argument #{} (${spelled}) must be of type {type_named}, ",
                position + 1,
            );
            let message = vec![said(start), self.value_name(tables, &argument), said(" given")];
            wrong.push((mir::Expression::And(Box::new(present(position)), Box::new(negated(holds))), message));
            match &parameter.default {
                Some(Some(default)) => {
                    let default = self.defaulted(tables, default, &taken)?;
                    values.push(when(present(position), value, default));
                }
                Some(None) => {
                    let message = format!("`createInvoker` of {name} with this default is not compiled yet.");
                    missing.push((negated(present(position)), Exception::Error, vec![said(message)]));
                    values.push(value);
                }
                None => {
                    let message = format!("{name} takes `{spelled}`, and was given no value for it.");
                    missing.push((negated(present(position)), Exception::ArgumentCount, vec![said(message)]));
                    values.push(value);
                }
            }
        }

        let mut checks = Vec::new();
        if let Some(receiver) = receiver {
            checks.push(self.receiver_check(tables, instance, &name, receiver)?);
        }
        let most = method.parameters.len();
        let plural = if most == 1 { "" } else { "s" };
        let many = vec![
            said(format!("{name} takes at most {most} argument{plural}, and was given ")),
            mir::Expression::IntToText(Box::new(count())),
            said("."),
        ];
        if !declared.variadic {
            checks.push((compare(mir::Binary::Greater, count(), int(most)), Exception::ArgumentCount, many));
        }
        checks.extend(missing);
        checks.extend(wrong.into_iter().map(|(test, message)| (test, Exception::Type, message)));
        let mut statements = before;
        statements.extend(checks.into_iter().map(|(condition, exception, message)| mir::Statement::If {
            condition,
            then: vec![mir::Statement::Evaluate(refused(exception, message, kind))],
            otherwise: Vec::new(),
        }));
        statements.extend(gathered);

        let taken = receiver.map(mir::Expression::Local).into_iter().chain(values).collect();
        statements.push(self.calls(tables, instance, method, wanted, types, taken)?);

        Some(written_invoker(tables, taken_by_function, locals, gives, false, statements))
    }

    /// The function a delegate runs: it takes the receiver, where the method has one, and each value the function type
    /// passes, and calls the method of the receiver's class with them.
    fn delegate_function(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        types: &[Concrete],
        before: Vec<mir::Statement>,
    ) -> Option<mir::FunctionId> {
        let (class, declared) = declared_in(tables, instance, &method.name)?;
        let type_arguments = bound(&declared.type_parameters, types)?;
        let gives = wanted.returns.as_ref().map(Concrete::kind);
        let receiver = (!declared.is_static).then_some(mir::Local(1));
        let passed = wanted.parameters.get(usize::from(receiver.is_some())..)?;
        let mut locals = vec![Type::Object];
        locals.extend(receiver.map(|_| Type::Object));
        let first = locals.len();
        locals.extend(passed.iter().map(Concrete::kind));
        let taken_by_function = locals.len();
        let argument = |position: usize, taken: &Concrete| {
            let found = passed.get(position)?;

            Some(converted(found, taken, mir::Expression::Local(mir::Local(first + position))))
        };

        let mut values = Vec::new();
        for (position, (written, parameter)) in declared.parameters.iter().zip(&method.parameters).enumerate() {
            let taken = written.with(&type_arguments)?;
            if declared.variadic && position + 1 == declared.parameters.len() {
                let (Concrete::List(element), Type::List(held)) = (&taken, taken.kind()) else {
                    return None;
                };
                let rest = (position..passed.len()).map(|position| argument(position, element));
                values.push(mir::Expression::List(held, rest.collect::<Option<Vec<_>>>()?));
            } else if position < passed.len() {
                values.push(argument(position, &taken)?);
            } else {
                let Some(Some(default)) = &parameter.default else {
                    return None;
                };
                values.push(self.defaulted(tables, default, &taken)?);
            }
        }

        let mut statements = before;
        if let Some(receiver) = receiver {
            let name = named(class, &method.name);
            let (condition, exception, message) = self.receiver_check(tables, instance, &name, receiver)?;
            let then = vec![mir::Statement::Evaluate(refused(exception, message, gives.unwrap_or(Type::Mixed)))];
            statements.push(mir::Statement::If { condition, then, otherwise: Vec::new() });
        }
        let taken = receiver.map(mir::Expression::Local).into_iter().chain(values).collect();
        statements.push(self.calls(tables, instance, method, wanted, types, taken)?);

        let own = declared.returns.as_ref().and_then(|written| Some(written.with(&type_arguments)?.kind()));
        if gives == Some(Type::Async) && own.is_some_and(|own| own != Type::Async) {
            return Some(written_invoker(tables, taken_by_function, locals, own, true, statements));
        }

        Some(written_invoker(tables, taken_by_function, locals, gives, false, statements))
    }

    /// The test a receiver of another class fails, with what it then throws.
    fn receiver_check(
        &self,
        tables: &Tables,
        instance: &Instance,
        name: &str,
        receiver: mir::Local,
    ) -> Option<(mir::Expression, Exception, Vec<mir::Expression>)> {
        let held = mir::Expression::Boxed(Type::Object, Box::new(mir::Expression::Local(receiver)));
        let own = self.classes_extending(tables, instance)?;
        let is = mir::Expression::IsOf(own, Box::new(held.clone()));
        let start = format!(
            "{name} takes a receiver of `{}`, and was given ",
            backslashed(&tables.templates.get(&instance.class)?.name),
        );
        let message = vec![said(start), self.value_name(tables, &held), said(".")];

        Some((mir::Expression::Unary(mir::Unary::Not, Box::new(is)), Exception::Type, message))
    }

    /// The call of `method` with the values `taken`, whose result the function type gives.
    fn calls(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        types: &[Concrete],
        taken: Vec<mir::Expression>,
    ) -> Option<mir::Statement> {
        let (_, declared) = declared_in(tables, instance, &method.name)?;
        let type_arguments = bound(&declared.type_parameters, types)?;
        let signature = self.method_of(tables, instance, &method.name, types.to_vec())?;
        let made = mir::Expression::Call(signature.id, taken);
        let own = match &declared.returns {
            Some(written) => Some(written.with(&type_arguments)?.kind()),
            None => None,
        };

        Some(match (wanted.returns.as_ref().map(Concrete::kind), own) {
            (None, _) => mir::Statement::Evaluate(made),
            (Some(gives), Some(own)) if gives == own => mir::Statement::Return(Some(made)),
            // A method that gives its value where an `Async` of it is read runs as an `async` one.
            (Some(Type::Async), Some(_)) => mir::Statement::Return(Some(made)),
            (Some(Type::Mixed), Some(own)) => mir::Statement::Return(Some(mir::Expression::Boxed(own, Box::new(made)))),
            // A `void` method gives null where the type takes any value.
            (Some(Type::Mixed), None) => {
                let null = Box::new(mir::Expression::Null(Type::Mixed));

                mir::Statement::Return(Some(mir::Expression::Then(Box::new(made), null)))
            }
            _ => return None,
        })
    }

    /// What the invoker of `method` of the class of `instance` does first: it goes to the override of the receiver's
    /// class, which checks its own arguments and takes its own defaults.
    fn overriding(
        &self,
        tables: &Tables,
        instance: &Instance,
        method: &Method,
        wanted: &Wanted,
        types: &[Concrete],
    ) -> Option<Vec<mir::Statement>> {
        let (_, declared) = declared_in(tables, instance, &method.name)?;
        if declared.is_static {
            return Some(Vec::new());
        }
        let mut overrides: Vec<(usize, &Vec<u8>, &Declared)> = tables
            .templates
            .iter()
            .filter(|(key, template)| {
                **key != instance.class
                    && inheritance::is_a(&tables.templates, key, &instance.class)
                    && template.methods.iter().any(|held| held.name == method.name)
            })
            .map(|(key, template)| {
                let bases = std::iter::successors(Some(template), |held| tables.templates.get(held.base.as_ref()?));

                (bases.count(), key, template)
            })
            .collect();
        // The deepest override is tested first.
        overrides.sort_by_key(|(depth, key, _)| (std::cmp::Reverse(*depth), *key));

        let gives = wanted.returns.as_ref().map(Concrete::kind);
        let mut statements = Vec::new();
        for (_, key, template) in overrides {
            let held = template.reflected_methods.iter().find(|held| held.name == method.name)?;
            let own = Instance { class: key.clone(), arguments: Vec::new() };
            let goes = match self.effects_refusal(held, wanted) {
                Some(reason) => {
                    let message = vec![said(format!("{} {reason}", named(template, &method.name)))];
                    let thrown = refused(Exception::Argument, message, gives.unwrap_or(Type::Mixed));

                    vec![mir::Statement::Evaluate(thrown)]
                }
                None => {
                    let function = self.invoker_function(tables, &own, held, wanted, types, Vec::new())?;
                    // The closure, the receiver, and the list or each value the type passes.
                    let count = if wanted.spreads { 3 } else { 1 + wanted.parameters.len() };
                    let passed = (0..count).map(|local| mir::Expression::Local(mir::Local(local))).collect();
                    let call = mir::Expression::Call(function, passed);
                    if gives.is_some() {
                        vec![mir::Statement::Return(Some(call))]
                    } else {
                        vec![mir::Statement::Evaluate(call), mir::Statement::Return(None)]
                    }
                }
            };
            let object = mir::Expression::Boxed(Type::Object, Box::new(mir::Expression::Local(mir::Local(1))));
            let of = Instance { class: key.clone(), arguments: Vec::new() };
            let is = mir::Expression::IsOf(self.classes_extending(tables, &of)?, Box::new(object));
            statements.push(mir::Statement::If { condition: is, then: goes, otherwise: Vec::new() });
        }

        Some(statements)
    }
}

/// Whether each value of the type `passed` is one of the type `taken`, or none where the answer is not compiled.
fn within(tables: &Tables, passed: &Concrete, taken: &Concrete) -> Option<bool> {
    let built_in =
        |found: &Concrete| matches!(found, Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text));

    Some(match (passed, taken) {
        _ if passed == taken || is_any(taken) => true,
        (Concrete::Object(passed), Concrete::Object(taken))
            if passed.arguments.is_empty() && taken.arguments.is_empty() =>
        {
            inheritance::is_a(&tables.templates, &passed.class, &taken.class)
        }
        (Concrete::Nullable(passed), Concrete::Nullable(taken)) => within(tables, passed, taken)?,
        (passed, Concrete::Nullable(taken)) => within(tables, passed, taken)?,
        (passed, taken) if built_in(passed) && built_in(taken) => false,
        _ => return None,
    })
}

/// `value`, of the type `passed`, as a place of the type `taken`, which it is within, holds it.
fn converted(passed: &Concrete, taken: &Concrete, value: mir::Expression) -> mir::Expression {
    if passed.kind() == taken.kind() {
        return value;
    }
    match taken.kind() {
        Type::Mixed => mir::Expression::Boxed(passed.kind(), Box::new(value)),
        _ => mir::Expression::Some(Box::new(value)),
    }
}

/// Writes the function of an invoker or a delegate.
fn written_invoker(
    tables: &Tables,
    parameters: usize,
    locals: Vec<Type>,
    returns: Option<Type>,
    asynchronous: bool,
    body: Vec<mir::Statement>,
) -> mir::FunctionId {
    let number = tables.number_function();
    let name = format!("invoker${}", number.0).into_bytes();
    let function = mir::Function { name, parameters, locals, returns, asynchronous, yields: None, body };
    tables.write_function(number, function);

    number
}

/// `Class.method`, as a message names it.
fn named(class: &Declared, method: &[u8]) -> String {
    format!("`{}.{}`", dotted(&class.name), String::from_utf8_lossy(method))
}

fn is_any(found: &Concrete) -> bool {
    match found {
        Concrete::Value(Type::Mixed) => true,
        Concrete::Nullable(held) => is_any(held),
        _ => false,
    }
}

/// The method `name` the class of `instance` declares or inherits, with the class that declares it.
fn declared_in<'tables>(
    tables: &'tables Tables,
    instance: &Instance,
    name: &[u8],
) -> Option<(&'tables Declared, &'tables DeclaredMethod)> {
    let mut class = tables.templates.get(&instance.class)?;
    loop {
        if let Some(method) = class.methods.iter().find(|method| method.name == name) {
            return Some((class, method));
        }
        class = tables.templates.get(class.base.as_ref()?)?;
    }
}

/// How the message of a wrong argument writes the type, as PHP writes it.
fn written_in_messages(tables: &Tables, kind: &Concrete) -> Option<String> {
    Some(match kind {
        Concrete::List(_) | Concrete::Map(..) => "array".to_owned(),
        Concrete::Nullable(held) => format!("?{}", written_in_messages(tables, held)?),
        _ => String::from_utf8_lossy(&type_text(&tables.templates, &tables.interfaces, kind)?).into_owned(),
    })
}
