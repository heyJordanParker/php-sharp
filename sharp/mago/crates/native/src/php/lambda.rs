//! A text's closures and arrow functions. Each is an object of a class of its own, which holds what it takes from the
//! code around it and runs it as `__invoke`.

use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mago_hash::HashMap;
use mago_syntax::cst::Access;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::FunctionLikeReturnTypeHint;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Node;
use mago_syntax::cst::Variable;

use super::Body;
use super::Declared;
use super::Enclosing;
use super::Field;
use super::Front;
use super::Used;
use super::Value;
use super::boxed;
use super::closures::variables;
use super::reads_this;
use super::reference::declare_shared;
use super::reference::declare_superglobals;
use super::script::CLOSURE_PARAMETERS;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The name a closure's class has until it is numbered, and the class that declares what it holds.
const CLOSURE: &[u8] = b"Closure";
const INVOKE: &[u8] = b"__invoke";

/// Whether the class is one a closure's object has.
pub(super) fn is_closure_class(class: &Declared<'_>) -> bool {
    class.full == CLOSURE && class.members.is_empty() && class.class.is_none()
}

/// What a closure with a parameter by reference is refused as, where a call of its variable doesn't run it. The code
/// that gets it writes a variable back as the call ends, so one that keeps the reference is refused too.
pub(super) const BY_REFERENCE_VALUE: &str = "A closure that takes a parameter by reference, used as a value";
const MAKE: &[u8] = b"__make";

/// The number of the next closure's class, which the table of names tells from every other.
static NUMBER: AtomicUsize = AtomicUsize::new(0);

/// A closure's class, the function its `__invoke` runs, and what that takes.
pub(super) struct Lambda {
    pub class: mir::ClassId,
    pub invoke: mir::FunctionId,
    /// The body of a closure with `yield`, which `invoke` gives a generator of.
    pub body: Option<mir::FunctionId>,
    pub name: Vec<u8>,
    pub taken: Vec<mir::Taken>,
    /// The text of the closure's function type, which its declared types write.
    pub text: Option<Vec<u8>>,
}

/// The name of the next closure's class. A text's closures are numbered as the program runs, and those of the compiled
/// files as it is built, so the two are named apart.
fn numbered(text: bool) -> Vec<u8> {
    let kind = if text { "text" } else { "" };

    format!("Closure@{kind}{}", NUMBER.fetch_add(1, Ordering::Relaxed)).into_bytes()
}

/// Where each `static` variable of the code stands, not looking into the closures it writes.
fn static_variables(node: Node<'_, '_>, found: &mut Vec<u32>) {
    if let Node::Closure(_) = node {
        return;
    }
    if let Node::Static(declared) = node {
        found.extend(declared.items.iter().map(|item| item.variable().span.start.offset));
    }
    node.visit_children(&mut |child| static_variables(child, found));
}

/// Whether the closure or arrow function holds a `yield` of its own.
fn closure_yields(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::ArrowFunction(arrow) => super::generator::yields(Node::Expression(arrow.expression)),
        Expression::Closure(closure) => {
            closure.body.statements.iter().any(|statement| super::generator::yields(Node::Statement(statement)))
        }
        _ => false,
    }
}

/// Whether the expression is a variable, or a part of one that is read and written with no code of the program run.
fn is_place(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Variable(Variable::Direct(variable)) => variable.name != b"$this",
        Expression::Access(Access::Property(_)) | Expression::ArrayAccess(_) => super::parameters::steady(expression),
        _ => false,
    }
}

impl Front<'_> {
    /// The type PHP# writes for a declared type, with `Any?` where none is declared, or none for a type it has no text
    /// for.
    fn hint_text(&self, hint: Option<&Hint<'_>>) -> Option<Vec<u8>> {
        let Some(hint) = hint else {
            return Some(b"Any?".to_vec());
        };

        Some(match hint {
            Hint::Parenthesized(inner) => return self.hint_text(Some(inner.hint)),
            Hint::Integer(_) => b"int".to_vec(),
            Hint::Float(_) => b"float".to_vec(),
            Hint::Bool(_) => b"bool".to_vec(),
            Hint::String(_) => b"string".to_vec(),
            Hint::Mixed(_) => b"Any?".to_vec(),
            Hint::Void(_) => b"void".to_vec(),
            Hint::Nullable(inner) => {
                let held = self.hint_text(Some(inner.hint))?;
                if held.ends_with(b"?") { held } else { [held.as_slice(), b"?"].concat() }
            }
            Hint::Identifier(name) => {
                let full = self.name_written(name)?;

                full.strip_prefix(b"\\").unwrap_or(full).to_vec()
            }
            _ => return None,
        })
    }

    /// The text of the function type a closure's declared types write, as `Function<int(string)>`.
    fn function_text(
        &self,
        parameters: &FunctionLikeParameterList<'_>,
        returned: Option<&FunctionLikeReturnTypeHint<'_>>,
    ) -> Option<Vec<u8>> {
        let mut taken = Vec::new();
        for parameter in parameters.parameters.iter() {
            taken.push(self.hint_text(parameter.hint.as_ref())?);
        }
        let gives = self.hint_text(returned.map(|returned| &returned.hint))?;

        Some([b"Function<".as_slice(), &gives, b"(", &taken.join(&b", "[..]), b")>"].concat())
    }

    /// The object a closure or an arrow function written in a text is.
    pub(super) fn lambda_value(&mut self, body: &Body, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        let (parameters, hint, fixed) = match expression {
            Expression::ArrowFunction(arrow) => {
                (&arrow.parameter_list, &arrow.return_type_hint, arrow.r#static.is_some())
            }
            Expression::Closure(closure) => {
                (&closure.parameter_list, &closure.return_type_hint, closure.r#static.is_some())
            }
            _ => return self.refuse(expression, "This expression"),
        };

        let named = std::mem::take(&mut self.enclosing.named);
        let statements = match expression {
            Expression::Closure(closure) => closure.body.statements.as_slice(),
            _ => &[],
        };
        let keeps = |parameter: &FunctionLikeParameter<'_>| {
            parameter.ampersand.is_some() && (self.script || self.closure_keeps(statements, parameter.variable.name))
        };
        if !named && parameters.parameters.iter().any(keeps) {
            return self.refuse(expression, BY_REFERENCE_VALUE);
        }
        let mut taken = Vec::new();
        let mut referenced = Vec::new();
        let mut reads = false;
        match expression {
            Expression::ArrowFunction(arrow) => {
                variables(Node::Expression(arrow.expression), &mut taken);
                taken.retain(|name| !parameters.parameters.iter().any(|parameter| parameter.variable.name == name));
                reads = reads_this(Node::Expression(arrow.expression));
            }
            Expression::Closure(closure) => {
                let used = closure.use_clause.iter().flat_map(|clause| clause.variables.iter());
                for variable in used {
                    if variable.ampersand.is_some() {
                        if !body.shared.contains_key(variable.variable.name) {
                            return self.refuse(expression, "A variable a closure takes by reference");
                        }
                        referenced.push(variable.variable.name.to_vec());
                    }
                    taken.push(variable.variable.name.to_vec());
                }
                for statement in closure.body.statements.iter() {
                    reads |= reads_this(Node::Statement(statement));
                }
            }
            _ => {}
        }
        if matches!(expression, Expression::ArrowFunction(_)) && taken.iter().any(|name| name == b"$GLOBALS") {
            return self.refuse(expression, "`$GLOBALS` in an arrow function");
        }
        let held_by = |name: &[u8]| body.names.contains_key(name) || body.shared.contains_key(name);
        taken.retain(|name| name != b"$this" && held_by(name));
        if reads && !fixed && body.names.contains_key(b"$this".as_slice()) {
            taken.push(b"$this".to_vec());
        }

        let mut held = Vec::with_capacity(taken.len());
        let mut kinds = Vec::with_capacity(taken.len());
        for name in &taken {
            if let Some(&holder) = body.shared.get(name.as_slice()) {
                let holder = mir::Expression::Local(holder);
                if referenced.contains(name) {
                    held.push(holder);
                    kinds.push((Type::Object, None));
                } else {
                    held.push(mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![holder]));
                    kinds.push((Type::Mixed, None));
                }
                continue;
            }
            let local = body.names.get(name.as_slice()).copied();
            let kind = local.and_then(|local| Some((*body.locals.get(local.0)?, *body.classes.get(local.0)?)));
            let (Some(local), Some(kind)) = (local, kind) else {
                return self.refuse(expression, "A variable a closure takes that is not set");
            };
            held.push(mir::Expression::Local(local));
            kinds.push(kind);
        }

        let place = self.classes.len();
        self.classes.push(Declared {
            file: self.file,
            strict: 0,
            name: CLOSURE,
            full: CLOSURE,
            unit: 0,
            members: &[],
            implements: Vec::new(),
            class: None,
            anonymous: None,
            parent: None,
            enumeration: None,
            traits: Vec::new(),
            is_trait: false,
            written: None,
            attributes: &[],
        });
        let fields = kinds.iter().map(|kind| {
            Rc::new(Field {
                name: b"",
                kind: *kind,
                default: None,
                text: 0,
                public: false,
                private: true,
                writers: 0,
                declared_by: CLOSURE,
                check: None,
                written: Vec::new(),
                classes: Vec::new(),
            })
        });
        let class = mir::ClassId(self.used.len());
        let mut properties: Vec<_> = fields.collect();
        // Each closure object keeps its own `static` variables, in fields that follow what it takes.
        let mut statics = Vec::new();
        if let Expression::Closure(closure) = expression
            && !self.script
        {
            for statement in closure.body.statements.iter() {
                static_variables(Node::Statement(statement), &mut statics);
            }
        }
        let mut kept = HashMap::default();
        for offset in statics {
            kept.insert(offset, (class, properties.len()));
            properties.push(super::scope::kept(CLOSURE));
        }
        self.used.push(Used {
            declared: place,
            properties,
            statics: None,
            first_values: Vec::new(),
            inherited: Vec::new(),
        });

        let make = self.function_of(place, MAKE);
        let invoke = self.function_of(place, INVOKE);
        let name = numbered(self.script);
        let mut defaults = Vec::with_capacity(parameters.parameters.len());
        for parameter in parameters.parameters.iter() {
            let mut default = match &parameter.default_value {
                Some(default) => Some(self.standing(default.value, (Type::Mixed, None))?),
                None => None,
            };
            let mut taken = parameter.variable.name.to_vec();
            // A call by name gathers the arguments of a variadic parameter, and gives it none as an empty array.
            if parameter.ellipsis.is_some() {
                let none = mir::Expression::ArrayOf(Vec::new());
                default = Some(mir::Expression::Boxed(Type::Array, Box::new(none)));
                taken.splice(0..0, *b"...");
            } else if parameter.ampersand.is_some() {
                taken.insert(0, b'&');
            }
            // The call checks each argument it gathers, and the closure checks its other parameters itself.
            let gathered = parameter.hint.as_ref().filter(|_| parameter.ellipsis.is_some() && !self.script);
            defaults.push(mir::Taken {
                name: taken,
                written: gathered.map_or_else(Vec::new, |hint| self.property_type_written(hint)),
                mask: gathered.and_then(super::mask),
                default,
                object: None,
                convert: None,
            });
        }
        // A closure with `yield` is a method that gives a generator of another, and both take what a call by name gives.
        let body = (!self.script && closure_yields(expression)).then(|| {
            let hidden = [super::YIELDS, &name, b"\x03", INVOKE].concat();
            self.function_of(place, &hidden)
        });
        let text = self.function_text(parameters, hint.as_ref());
        self.describe_closure(&name, expression);
        self.lambdas.push(Lambda { class, invoke, body, name: name.clone(), taken: defaults, text });
        if !self.script {
            (self.runs_text, self.raises) = (true, true);
        }

        let mut locals = vec![Type::Object];
        locals.extend(kinds.iter().map(|kind| kind.0));
        let mut stored: Vec<_> = (0..taken.len())
            .map(|at| {
                let object = Box::new(mir::Expression::Local(mir::Local(0)));
                let value = Box::new(mir::Expression::Local(mir::Local(at + 1)));
                mir::Statement::Evaluate(mir::Expression::SetField(object, class, at, value))
            })
            .collect();
        stored.push(mir::Statement::Return(None));
        let maker = mir::Function {
            yields: None,
            asynchronous: false,
            name: MAKE.to_vec(),
            parameters: locals.len(),
            locals,
            returns: None,
            body: stored,
        };
        self.closures.insert(make.0 - self.first, maker);

        let mut inner = Body { returns: Some((Type::Mixed, None)), kept, ..Body::default() };
        let this = inner.temporary((Type::Object, Some(place)));
        let outer = self.enclosing.clone();
        let line = self.line_of(expression);
        let within = if outer.written.is_empty() { self.file.as_bytes() } else { &outer.written };
        let named = [b"{closure:".as_slice(), within, format!(":{line}}}").as_bytes()].concat();
        let bound = outer.bound
            && match expression {
                Expression::ArrowFunction(arrow) => arrow.r#static.is_none(),
                Expression::Closure(closure) => closure.r#static.is_none(),
                _ => false,
            };
        let shown = match outer.class.as_slice() {
            b"" => named.clone(),
            class => [class, b"::", &named].concat(),
        };
        self.enclosing = Enclosing { class: outer.class.clone(), bound, written: named, ..Enclosing::default() };
        let mut statements = vec![mir::Statement::Shown(shown)];
        if bound {
            statements.push(mir::Statement::Instance);
        }
        let count = self.script_parameters(CLOSURE_PARAMETERS, &mut inner, parameters, &mut statements)?;
        let passed = (1..=parameters.parameters.len()).map(mir::Local).collect();
        self.take_arguments(&mut inner, Node::Expression(expression), None, passed, &mut statements);
        for (at, (name, kind)) in taken.iter().zip(&kinds).enumerate() {
            let local = if referenced.contains(name) {
                let holder = inner.temporary(*kind);
                inner.shared.insert(name.clone(), holder);
                inner.set.insert(name.clone());
                holder
            } else {
                self.store(&mut inner, expression, name, *kind)?
            };
            let object = Box::new(mir::Expression::Local(this));
            statements.push(mir::Statement::Set(local, mir::Expression::Field(object, class, at)));
        }
        let generator = closure_yields(expression);
        // A compiled closure with `yield` gives a `Generator` of a body that is a method of its own.
        let suspends = generator && !self.script;
        inner.suspends = suspends;
        if !generator {
            inner.checked = self.check_of(hint.as_ref().map(|hint| &hint.hint));
            if inner.checked.is_some() {
                inner.returned = self.script_classes(hint.as_ref().map(|hint| &hint.hint))?;
            }
        }
        if !self.script {
            let named = std::iter::once(Node::Expression(expression));
            declare_superglobals(&mut inner, named, &mut statements);
        }
        match expression {
            Expression::ArrowFunction(arrow) => {
                let line = self.line_of(arrow.expression);
                statements.push(mir::Statement::Line(mir::Site { file: self.file.to_owned(), line }));
                let mut given = self.value_of(&mut inner, arrow.expression, Type::Mixed)?;
                if let Some(mask) = inner.checked {
                    given = self.check(mask, given, super::UNTOLD);
                    if let mir::Expression::Checked(.., classes) = &mut given {
                        classes.clone_from(&inner.returned);
                    }
                }
                statements.push(mir::Statement::Return(Some(given)));
            }
            Expression::Closure(closure) => {
                let block = closure.body.statements.as_slice();
                declare_shared(&mut inner, block, &mut statements);
                for statement in self.leading_globals(&mut inner, block, &mut statements)? {
                    self.statement(&mut inner, statement, &mut statements)?;
                }
            }
            _ => {}
        }
        self.enclosing = outer;
        let null = mir::Expression::Null(Type::Mixed);
        if suspends {
            let hidden = [super::YIELDS, &name, b"\x03", INVOKE].concat();
            let taking = parameters.parameters.len();
            let locals = inner.locals[..=taking].to_vec();
            let body = self.function_of(place, &hidden);
            let shown = [&name, b"::".as_slice(), &hidden].concat();
            let written = super::script::scripted(&shown, count, inner, statements, null);
            self.closures.insert(body.0 - self.first, written);
            (self.runs_text, self.raises) = (true, true);
            let taken = |at: usize| {
                let value = mir::Expression::Local(mir::Local(at));
                if locals[at] == Type::Mixed { value } else { super::boxed(locals[at], value) }
            };
            let callee =
                [mir::Item::Next(taken(0)), mir::Item::Next(super::boxed(Type::Text, mir::Expression::Text(hidden)))];
            let passed = (1..=taking).map(|at| {
                if parameters.parameters.iter().nth(at - 1).is_some_and(|parameter| parameter.ellipsis.is_some()) {
                    mir::Item::Spread(taken(at))
                } else {
                    mir::Item::Next(taken(at))
                }
            });
            let passed = vec![
                super::boxed(Type::Array, mir::Expression::ArrayOf(callee.into())),
                super::boxed(Type::Array, mir::Expression::ArrayOf(passed.collect())),
            ];
            let started = mir::Expression::Runtime("sharp_generator", Type::Mixed, passed);
            let visible = mir::Function {
                yields: None,
                asynchronous: false,
                name: [&name, b"::".as_slice(), INVOKE].concat(),
                parameters: locals.len(),
                locals,
                returns: Some(Type::Mixed),
                body: vec![mir::Statement::Return(Some(started))],
            };
            self.closures.insert(invoke.0 - self.first, visible);

            return Ok((mir::Expression::New(class, make, held), Type::Object));
        }
        let written =
            super::script::scripted(&[&name, b"::".as_slice(), INVOKE].concat(), count, inner, statements, null);
        self.closures.insert(invoke.0 - self.first, written);

        Ok((mir::Expression::New(class, make, held), Type::Object))
    }

    /// Keeps which parameters of the closure that `value` writes take a reference, for the variable it is assigned to, and
    /// forgets what the variable held before.
    pub(super) fn take_closure(&mut self, name: &[u8], value: &Expression<'_>) {
        self.enclosing.named = false;
        match value {
            Expression::Closure(closure)
                if closure.parameter_list.parameters.iter().any(|one| one.ampersand.is_some()) =>
            {
                let references = closure.parameter_list.parameters.iter().map(|one| one.ampersand.is_some()).collect();
                self.enclosing.closures.insert(name.to_vec(), references);
                self.enclosing.named = true;
            }
            _ => {
                self.enclosing.closures.remove(name);
            }
        }
    }

    /// A call of a value: a closure, a function's name, or a class or object and a method's name.
    pub(super) fn value_call(
        &mut self,
        body: &mut Body,
        callee: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let may_write = |(at, argument): (usize, &&Expression<'_>)| {
            at < 64 && self.references & (1 << at) != 0 && is_place(argument)
        };
        if !arguments.iter().enumerate().any(may_write) {
            return self.value_called_with(body, callee, arguments);
        }

        self.referencing_call(body, callee, arguments)
    }

    /// A call of a value that may take a variable by reference, which it says as the program runs. The variable then
    /// passes as a shared value, and holds what the call left in that as it ends.
    fn referencing_call(
        &mut self,
        body: &mut Body,
        callee: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let value_held = body.temporary((Type::Mixed, None));
        let places = body.temporary((Type::Int, None));
        let value = self.value_of(body, callee, Type::Mixed)?;
        let asked = mir::Expression::Runtime("sharp_references", Type::Int, vec![mir::Expression::Local(value_held)]);
        let before = vec![mir::Statement::Set(value_held, value), mir::Statement::Set(places, asked)];
        let from = body.back.len();
        let mut passed = vec![mir::Expression::Local(value_held)];
        for (at, &argument) in arguments.iter().enumerate() {
            if at >= 64 || self.references & (1 << at) == 0 || !is_place(argument) {
                passed.push(self.value_of(body, argument, Type::Mixed)?);
                continue;
            }
            let bit = mir::Expression::Int((1u64 << at).cast_signed());
            let asked = Box::new(mir::Expression::Local(places));
            let masked = mir::Expression::Binary(mir::Binary::BitwiseAnd, Type::Int, asked, Box::new(bit));
            let none = Box::new(mir::Expression::Int(0));
            let writes = mir::Expression::Binary(mir::Binary::NotEqual, Type::Int, Box::new(masked), none);
            let since = body.back.len();
            let (value, shared) = match argument {
                Expression::Variable(Variable::Direct(variable)) => {
                    let name = variable.name;
                    // A variable nothing set yet is one the call sets.
                    let held = body.names.contains_key(name) || body.shared.contains_key(name);
                    let value = if held {
                        self.value_of(body, argument, Type::Mixed)?
                    } else {
                        mir::Expression::Null(Type::Mixed)
                    };

                    (value, self.referenced_variable(body, name, argument, (Type::Mixed, None), super::UNTOLD)?)
                }
                _ => {
                    let value = self.value_of(body, argument, Type::Mixed)?;

                    (value, self.referenced_part(body, None, argument, super::UNTOLD)?)
                }
            };
            let then = body.back.split_off(since);
            if !then.is_empty() {
                body.back.push(mir::Statement::If { condition: writes.clone(), then, otherwise: Vec::new() });
            }
            let shared = boxed(Type::Object, shared);
            passed.push(mir::Expression::Conditional(Box::new(writes), Box::new(shared), Box::new(value)));
        }
        let (ran, kind) = self.value_called(callee, passed)?;
        let mut after = body.back.split_off(from);
        after.push(mir::Statement::Set(value_held, mir::Expression::Null(Type::Mixed)));

        Ok((mir::Expression::Around(before, Box::new(ran), after), kind))
    }

    /// A call of a value that takes each argument as it is.
    pub(super) fn value_called_with(
        &mut self,
        body: &mut Body,
        callee: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let mut passed = vec![self.value_of(body, callee, Type::Mixed)?];
        for argument in arguments {
            passed.push(self.value_of(body, argument, Type::Mixed)?);
        }

        self.value_called(callee, passed)
    }

    /// A call of a variable that holds a closure written in the code, which takes each variable that a parameter by
    /// reference is passed as its shared value, and the variable holds what the closure left in it when the call ends.
    pub(super) fn closure_call(
        &mut self,
        body: &mut Body,
        callee: &Expression<'_>,
        arguments: &[&Expression<'_>],
        references: &[bool],
    ) -> Result<Value, Unsupported> {
        let from = body.back.len();
        self.enclosing.calling = true;
        let closure = self.value_of(body, callee, Type::Mixed);
        self.enclosing.calling = false;
        let mut passed = vec![closure?];
        for (at, argument) in arguments.iter().enumerate() {
            if !references.get(at).is_some_and(|referenced| *referenced) {
                passed.push(self.value_of(body, argument, Type::Mixed)?);
                continue;
            }
            let Expression::Variable(Variable::Direct(variable)) = argument else {
                return self.refuse(argument, "A reference of this form");
            };
            let shared = self.referenced_variable(body, variable.name, argument, (Type::Mixed, None), super::UNTOLD)?;
            passed.push(boxed(Type::Object, shared));
        }
        let (ran, kind) = self.value_called(callee, passed)?;

        Ok((Self::written_back(body, from, ran), kind))
    }

    pub(super) fn value_called(
        &mut self,
        callee: &Expression<'_>,
        passed: Vec<mir::Expression>,
    ) -> Result<Value, Unsupported> {
        if !self.script {
            (self.runs_text, self.raises) = (true, true);
        }

        let ran = mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed);

        Ok((self.located(callee, ran), Type::Mixed))
    }
}
