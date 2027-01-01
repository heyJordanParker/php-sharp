//! A method that takes optional parameters past those of the interface that declares it. A call through the interface
//! gives it fewer arguments, so a function with the interface's parameters calls it, with the defaults for the rest.

use super::Body;
use super::Front;
use super::UNTOLD;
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
        let (wanted, gives) = self.signature(found, declared)?;
        let Some(method) = self.find_method(held, name) else {
            return Err(self.unsupported("A bridge to no method"));
        };
        let (kinds, returned) = self.signature(held, method)?;
        // A call through the interface takes what the interface gives, which is nothing where it declares `void`.
        let returns = gives.and(returned);
        let mut body = Body { returns, ..Body::default() };
        let this = body.temporary((Type::Object, Some(held)));
        let mut arguments = vec![mir::Expression::Local(this)];
        for kind in &wanted {
            arguments.push(mir::Expression::Local(body.temporary(*kind)));
        }
        let parameters = arguments.len();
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
                    let value = self.value_as(&mut Body::default(), default.value, element, UNTOLD)?;
                    Ok(Self::referenced_default(value, element.0))
                })
            } else {
                self.value_as(&mut Body::default(), default.value, *kind, UNTOLD)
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
        let statements = match returns {
            Some(_) => vec![mir::Statement::Return(Some(call))],
            None => vec![mir::Statement::Evaluate(call)],
        };

        Ok(self.written(held, word, parameters, body, returns, statements))
    }
}
