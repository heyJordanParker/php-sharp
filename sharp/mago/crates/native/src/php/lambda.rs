//! A text's closures and arrow functions. Each is an object of a class of its own, which holds what it takes from the
//! code around it and runs it as `__invoke`.

use std::rc::Rc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

use super::Body;
use super::Declared;
use super::Field;
use super::Front;
use super::Used;
use super::Value;
use super::closures::variables;
use super::reads_this;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// The name a closure's class has until it is numbered, and the class that declares what it holds.
const CLOSURE: &[u8] = b"Closure";
const INVOKE: &[u8] = b"__invoke";
const MAKE: &[u8] = b"__make";

/// The number of the next closure's class, which the table of names tells from every other.
static NUMBER: AtomicUsize = AtomicUsize::new(0);

/// A closure's class, the function its `__invoke` runs, and what that takes.
pub(super) struct Lambda {
    pub class: mir::ClassId,
    pub invoke: mir::FunctionId,
    pub name: Vec<u8>,
    pub taken: Vec<mir::Taken>,
}

/// The name of the next closure's class.
fn numbered() -> Vec<u8> {
    format!("Closure@{}", NUMBER.fetch_add(1, Ordering::Relaxed)).into_bytes()
}

impl Front<'_> {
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

        let mut taken = Vec::new();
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
                        return self.refuse(expression, "A variable a closure takes by reference");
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
        taken.retain(|name| name != b"$this" && body.names.contains_key(name.as_slice()));
        if reads && !fixed && body.names.contains_key(b"$this".as_slice()) {
            taken.push(b"$this".to_vec());
        }

        let mut held = Vec::with_capacity(taken.len());
        let mut kinds = Vec::with_capacity(taken.len());
        for name in &taken {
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
        });
        let fields = kinds.iter().map(|kind| {
            Rc::new(Field {
                name: b"",
                kind: *kind,
                default: None,
                public: false,
                private: true,
                declared_by: CLOSURE,
                check: None,
                written: Vec::new(),
                classes: Vec::new(),
            })
        });
        let class = mir::ClassId(self.used.len());
        let properties = fields.collect();
        self.used.push(Used { declared: place, properties, statics: None, inherited: Vec::new() });

        let make = self.function_of(place, MAKE);
        let invoke = self.function_of(place, INVOKE);
        let name = numbered();
        let mut defaults = Vec::with_capacity(parameters.parameters.len());
        for parameter in parameters.parameters.iter() {
            let default = match &parameter.default_value {
                Some(default) => Some(self.value_of(&mut Body::default(), default.value, Type::Mixed)?),
                None => None,
            };
            let taken = parameter.variable.name.to_vec();
            defaults.push(mir::Taken { name: taken, written: Vec::new(), mask: None, default });
        }
        self.lambdas.push(Lambda { class, invoke, name: name.clone(), taken: defaults });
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

        let mut inner = Body { returns: Some((Type::Mixed, None)), ..Body::default() };
        let this = inner.temporary((Type::Object, Some(place)));
        let mut statements = Vec::new();
        self.script_parameters(b"{closure}", &mut inner, parameters, &mut statements)?;
        let count = inner.locals.len();
        for (at, (name, kind)) in taken.iter().zip(&kinds).enumerate() {
            let local = self.store(&mut inner, expression, name, *kind)?;
            let object = Box::new(mir::Expression::Local(this));
            statements.push(mir::Statement::Set(local, mir::Expression::Field(object, class, at)));
        }
        let generator = match expression {
            Expression::ArrowFunction(arrow) => super::generator::yields(Node::Expression(arrow.expression)),
            Expression::Closure(closure) => {
                closure.body.statements.iter().any(|statement| super::generator::yields(Node::Statement(statement)))
            }
            _ => false,
        };
        if !generator {
            inner.checked = self.check_of(hint.as_ref().map(|hint| &hint.hint));
            if inner.checked.is_some() {
                inner.returned = self.script_classes(hint.as_ref().map(|hint| &hint.hint))?;
            }
        }
        match expression {
            Expression::ArrowFunction(arrow) => {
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
                for statement in self.leading_globals(&mut inner, block, &mut statements)? {
                    self.statement(&mut inner, statement, &mut statements)?;
                }
            }
            _ => {}
        }
        let null = mir::Expression::Null(Type::Mixed);
        let written =
            super::script::scripted(&[&name, b"::".as_slice(), INVOKE].concat(), count, inner, statements, null);
        self.closures.insert(invoke.0 - self.first, written);

        Ok((mir::Expression::New(class, make, held), Type::Object))
    }

    /// A call of a value: a closure, a function's name, or a class or object and a method's name.
    pub(super) fn value_call(
        &mut self,
        body: &mut Body,
        callee: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let mut passed = vec![self.value_of(body, callee, Type::Mixed)?];
        for argument in arguments {
            passed.push(self.value_of(body, argument, Type::Mixed)?);
        }

        if !self.script {
            (self.runs_text, self.raises) = (true, true);
        }

        Ok((mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed), Type::Mixed))
    }
}
