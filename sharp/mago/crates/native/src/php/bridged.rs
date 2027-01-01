//! A method that takes or gives other than the interface that declares it says: optional parameters past the
//! interface's, a wider type of one, or a narrower type of what it gives. A call through the interface passes what the
//! interface takes, so a function with the interface's parameters calls the method.

use mago_syntax::cst::Method;

use super::Body;
use super::Front;
use super::Kind;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

/// What a bridge's name starts with, then the interface's place among the classes, a space, and the method's name. No
/// method has the name.
pub(super) const THROUGH: &[u8] = b"->through ";

impl Front<'_> {
    /// The function a call through the interface runs for an object of the class, which calls the method `held` has.
    pub(super) fn bridge_of(&mut self, interface: usize, held: usize, name: &[u8], object: usize) -> mir::FunctionId {
        let word = [THROUGH, interface.to_string().as_bytes(), b" ", name].concat();
        let place = self
            .called
            .iter()
            .position(|(called, method, bound)| *called == held && *bound == object && *method == word);
        let place = place.unwrap_or_else(|| {
            self.called.push((held, word, object));
            self.called.len() - 1
        });

        mir::FunctionId(self.first + place)
    }

    /// The bridge the word names, for the objects of the class `static` names.
    pub(super) fn bridge_function(&mut self, held: usize, word: &[u8]) -> Result<mir::Function, Unsupported> {
        let rest = word.strip_prefix(THROUGH).unwrap_or_default();
        let at = rest.iter().position(|byte| *byte == b' ').unwrap_or(rest.len());
        let interface = std::str::from_utf8(&rest[..at]).ok().and_then(|place| place.parse::<usize>().ok());
        let (Some(interface), Some(name)) = (interface, rest.get(at + 1..)) else {
            return Err(self.unsupported("A bridge that names no interface"));
        };
        let object = self.bound;
        let Some((found, declared)) = self.method_of(interface, name) else {
            return Err(self.unsupported("A bridge of no method"));
        };
        let (wanted, returns) = self.signature(found, declared)?;
        let mut body = Body { returns, ..Body::default() };
        let this = body.temporary((Type::Object, Some(held)));
        let mut arguments = vec![mir::Expression::Local(this)];
        for kind in &wanted {
            arguments.push(mir::Expression::Local(body.temporary(*kind)));
        }
        let parameters = arguments.len();
        let method = self.find_method(held, name);
        let statements = match method
            .map(|method| self.bridged(held, object, (method, name), (&wanted, returns), arguments))
        {
            Some(Ok(statements)) => statements,
            // What is no method the interface's call can run throws where the call does.
            refused => {
                let why = refused.and_then(Result::err).map_or("A method the class does not have", |why| why.construct);
                let called = [self.classes[held].full, b"::", name].concat();
                let message = [why.as_bytes(), b" is not compiled yet, in ", &called, b"."].concat();
                let line = method.map_or(0, |method| self.line_of(method));
                vec![mir::Statement::Throw(self.error_made(b"Error", line, mir::Expression::Text(message))?)]
            }
        };

        Ok(self.written(held, word, parameters, body, returns, statements))
    }

    /// The call of the method with what the interface's call passes, each value as the type the method takes, and what
    /// it gives as the type the interface does.
    fn bridged(
        &mut self,
        held: usize,
        object: usize,
        (method, name): (&Method<'_>, &[u8]),
        (wanted, gives): (&[Kind], Option<Kind>),
        mut arguments: Vec<mir::Expression>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let differs = "A method whose signature differs from its interface's";
        let (kinds, returned) = self.signature(held, method)?;
        if kinds.len() < wanted.len() {
            return Err(self.unsupported(differs));
        }
        for ((argument, kind), (taken, _)) in arguments.iter_mut().skip(1).zip(wanted).zip(&kinds) {
            if kind.0 == *taken {
                continue;
            }
            // A parameter by reference takes a shared value in either.
            if *taken != Type::Mixed || kind.0 == Type::Object && kind.1.is_none() {
                return Err(self.unsupported(differs));
            }
            let value = std::mem::replace(argument, mir::Expression::Null(Type::Mixed));
            *argument = super::boxed(kind.0, value);
        }
        // A default reads the names of the method's own class.
        let text = self.declaring(held, name).map_or(held, |(text, _)| text);
        let outer = self.enter((held, text));
        let mut left_out = Ok(());
        for (parameter, kind) in method.parameter_list.parameters.iter().zip(&kinds).skip(wanted.len()) {
            let Some(default) = parameter.default_value.as_ref() else {
                left_out = Err(self.unsupported("A parameter past the interface's that has no default"));
                break;
            };
            let value = if parameter.ampersand.is_some() {
                self.kind(parameter, parameter.hint.as_ref()).and_then(|element| {
                    let value = self.standing(default.value, element)?;
                    Ok(Self::referenced_default(value, element.0))
                })
            } else {
                self.standing(default.value, *kind)
            };
            match value {
                Ok(value) => arguments.push(value),
                Err(error) => {
                    left_out = Err(error);
                    break;
                }
            }
        }
        self.enter(outer);
        left_out?;
        let call = mir::Expression::Call(self.function_bound(held, name, object), arguments);
        let answer = match (gives, returned) {
            (None, _) => return Ok(vec![mir::Statement::Evaluate(call)]),
            (Some((Type::Mixed, _)), None) => {
                let nothing = mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed)));

                return Ok(vec![mir::Statement::Evaluate(call), nothing]);
            }
            (Some((one, _)), Some((other, _))) if one == other => call,
            (Some((Type::Mixed, _)), Some((kind, _))) => super::boxed(kind, call),
            // A method with no type gives what the interface of PHP's own says it does.
            (Some((Type::Object, Some(wanted))), Some((Type::Mixed, _))) => {
                self.instance(wanted, call, super::UNTOLD)?
            }
            (Some((kind, _)), Some((Type::Mixed, _))) if kind != Type::Object => {
                mir::Expression::Cast(kind, Box::new(call))
            }
            _ => return Err(self.unsupported(differs)),
        };

        Ok(vec![mir::Statement::Return(Some(answer))])
    }
}
