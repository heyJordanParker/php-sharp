//! PHP's functions that take a closure. A closure written in the call that only returns a value has no object: its code
//! is the body of one function of its own, which reads the array and calls no other. Every other callback is a value the
//! library's function calls.

use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::Front;
use super::Unsupported;
use super::Value;
use super::boxed;
use crate::mir;
use crate::mir::Type;

/// What a call of one of the functions does with what the closure gives for each entry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Over {
    Map,
    Filter,
    Any,
    All,
}

impl Over {
    /// The function of this name, and the places of its closure and its array.
    pub(super) fn named(name: &[u8]) -> Option<(Over, usize, usize)> {
        match name {
            b"array_map" => Some((Over::Map, 0, 1)),
            b"array_filter" => Some((Over::Filter, 1, 0)),
            b"array_any" => Some((Over::Any, 1, 0)),
            b"array_all" => Some((Over::All, 1, 0)),
            _ => None,
        }
    }
}

/// A closure as a call writes it: its parameters, the one expression it gives, and each variable of the code around it
/// that it names.
struct Closure<'call> {
    parameters: &'call FunctionLikeParameterList<'call>,
    gives: &'call Expression<'call>,
    reads: Vec<Vec<u8>>,
}

pub(super) fn variables(node: Node<'_, '_>, found: &mut Vec<Vec<u8>>) {
    if let Node::DirectVariable(variable) = node
        && !found.iter().any(|name| name == variable.name)
    {
        found.push(variable.name.to_vec());
    }
    node.visit_children(&mut |child| variables(child, found));
}

impl Front<'_> {
    /// The closure the call writes, when the loop can run it: one that only returns a value, takes by value no more
    /// than it is given, and reads variables that are set.
    fn looped<'call>(&self, body: &Body, expression: &'call Expression<'call>, over: Over) -> Option<Closure<'call>> {
        let (parameters, gives) = match expression {
            Expression::ArrowFunction(arrow) => (&arrow.parameter_list, arrow.expression),
            Expression::Closure(closure) => {
                let mut statements = closure.body.statements.iter();
                match (statements.next(), statements.next()) {
                    (Some(Statement::Return(only)), None) => (&closure.parameter_list, only.value?),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let most = if over == Over::Map { 1 } else { 2 };
        let taken = parameters.parameters.iter().all(|parameter| {
            parameter.ampersand.is_none()
                && parameter.ellipsis.is_none()
                && self.kind(parameter, parameter.hint.as_ref()).is_ok_and(|(kind, _)| kind != Type::Object)
        });
        if parameters.parameters.len() > most || !taken {
            return None;
        }
        let mut reads = Vec::new();
        variables(Node::Expression(gives), &mut reads);
        reads.retain(|name| !parameters.parameters.iter().any(|parameter| parameter.variable.name == name));
        let set = reads.iter().all(|name| body.names.contains_key(name) && (self.dynamic() || body.set.contains(name)));

        set.then_some(Closure { parameters, gives, reads })
    }

    /// A call of one of the functions, as a call of the function that walks the array, or else of the library's.
    pub(super) fn over<'call>(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&'call Expression<'call>],
        (over, callback, array): (Over, usize, usize),
    ) -> Result<Value, Unsupported> {
        let closure = match arguments {
            [_, _] => self.looped(body, arguments[callback], over),
            _ => None,
        };
        let Some(closure) = closure else {
            let returns = match over {
                Over::Map | Over::Filter => Type::Array,
                Over::Any | Over::All => Type::Bool,
            };
            let mut passed = vec![boxed(Type::Text, mir::Expression::Text(name.to_vec()))];
            for argument in arguments {
                passed.push(self.value_of(body, argument, Type::Mixed)?);
            }
            if !self.script {
                (self.runs_text, self.raises) = (true, true);
            }
            let called = mir::Expression::Runtime("sharp_call_value", Type::Mixed, passed);

            return Ok((mir::Expression::Cast(returns, Box::new(called)), returns));
        };
        let array = self.value_of(body, arguments[array], Type::Array)?;

        let mut inner = Body::default();
        let walked = inner.temporary((Type::Array, None));
        let mut passed = vec![array];
        for name in &closure.reads {
            let held = body.names.get(name).copied();
            let Some((held, kind)) = held.and_then(|held| Some((held, *body.locals.get(held.0)?))) else {
                return self.refuse(expression, "A closure that reads a variable that may not be set");
            };
            let local = inner.temporary((kind, body.classes.get(held.0).copied().flatten()));
            inner.names.insert(name.clone(), local);
            inner.set.insert(name.clone());
            passed.push(mir::Expression::Local(held));
        }
        let parameters = inner.locals.len();

        let entry = inner.temporary((Type::Mixed, None));
        let key = inner.temporary((Type::Mixed, None));
        let mut turn = Vec::new();
        for (parameter, given) in closure.parameters.parameters.iter().zip([entry, key]) {
            let kind = self.kind(parameter, parameter.hint.as_ref())?;
            let value = mir::Expression::Local(given);
            let check = self.check_of(parameter.hint.as_ref());
            let value = match (kind.0, self.mask_of(kind.0)) {
                (Type::Mixed, _) => match check {
                    Some(mask) => {
                        let mut checked = self.check(mask, value, super::UNTOLD);
                        if let mir::Expression::Checked(.., classes) = &mut checked {
                            *classes = self.script_classes(parameter.hint.as_ref())?;
                        }
                        checked
                    }
                    None => value,
                },
                (Type::Object, _) | (_, None) => return self.refuse(expression, "A closure that takes an object"),
                (scalar, Some(mask)) => {
                    let checked = self.check(mask, value, super::UNTOLD);
                    mir::Expression::Cast(scalar, Box::new(checked))
                }
            };
            let local = self.store(&mut inner, parameter, parameter.variable.name, kind)?;
            turn.push(mir::Statement::Set(local, value));
            self.widen(&mut inner, parameter.variable.name, &mut turn);
        }

        let out = inner.temporary((Type::Array, None));
        let keep = |value| mir::Statement::ArraySet(mir::Place::Local(out), mir::Expression::Local(key), value);
        let answer = |holds| mir::Statement::Return(Some(mir::Expression::Bool(holds)));
        let whole = mir::Statement::Return(Some(mir::Expression::Local(out)));
        let (returns, after) = match over {
            Over::Map => {
                let (value, kind) = self.value(&mut inner, closure.gives)?;
                turn.push(keep(boxed(kind, value)));
                (Type::Array, whole)
            }
            Over::Filter => {
                let condition = self.truth(&mut inner, closure.gives)?;
                let then = vec![keep(mir::Expression::Local(entry))];
                turn.push(mir::Statement::If { condition, then, otherwise: Vec::new() });
                (Type::Array, whole)
            }
            Over::Any => {
                let condition = self.truth(&mut inner, closure.gives)?;
                turn.push(mir::Statement::If { condition, then: vec![answer(true)], otherwise: Vec::new() });
                (Type::Bool, answer(false))
            }
            Over::All => {
                let condition = self.truth(&mut inner, closure.gives)?;
                turn.push(mir::Statement::If { condition, then: Vec::new(), otherwise: vec![answer(false)] });
                (Type::Bool, answer(true))
            }
        };
        let mut statements = Vec::new();
        if returns == Type::Array {
            statements.push(mir::Statement::Set(out, mir::Expression::ArrayOf(Vec::new())));
        }
        statements.push(mir::Statement::ForEach {
            array: walked,
            site: None,
            key: Some(key),
            value: entry,
            body: turn,
        });
        statements.push(after);

        // The number keeps each closure's name, and so its function, its own.
        let name = format!("{{closure {}}}", self.closures.len()).into_bytes();
        let offset = expression.span().start.offset;
        let function = self.function_of(self.class, &name);
        self.closures.insert(
            function.0 - self.first,
            mir::Function {
                yields: None,
                asynchronous: false,
                name: [name.as_slice(), format!(" at {offset}").as_bytes()].concat(),
                parameters,
                locals: inner.locals,
                returns: Some(returns),
                body: statements,
            },
        );

        Ok((mir::Expression::Call(function, passed), returns))
    }
}
