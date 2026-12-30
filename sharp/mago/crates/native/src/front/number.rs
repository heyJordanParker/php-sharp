//! `BcMath.Number`, which `Decimal` and `BigInteger` work with. A number never changes, so compiled code holds it in the
//! two words of a value of any type, as sharp/runtime's `decimal` lays them out, and each member is a function of the
//! runtime. The two structs write a number's text as their one field, and compiled code keeps the number there. PHP's
//! `RoundingMode`, which its `round` takes, is held as the `int` of its case.

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;

use super::Binding;
use super::Body;
use super::Front;
use super::Instance;
use super::Tables;
use super::Unsupported;
use crate::mir;
use crate::mir::Exception;
use crate::mir::Type;

/// The number's class, as the checker names it, in lowercase.
pub(super) const NUMBER: &[u8] = b"bcmath\\number";

/// The mode's enum, as the checker names it, in lowercase.
pub(super) const MODE: &[u8] = b"roundingmode";

/// The structs whose one field is a number's text, by their keys.
pub(super) const STRUCTS: [&[u8]; 2] = [b"sharp\\decimal", b"sharp\\biginteger"];

/// The cases of `RoundingMode`, in the order the runtime numbers them.
const MODES: [&[u8]; 8] = [
    b"HalfAwayFromZero",
    b"HalfTowardsZero",
    b"HalfEven",
    b"HalfOdd",
    b"TowardsZero",
    b"AwayFromZero",
    b"NegativeInfinity",
    b"PositiveInfinity",
];

impl<'program> Front<'program, '_> {
    /// Whether the standard library's `expression` holds a number. A program's own use of the class is not compiled.
    pub(super) fn holds_number(&self, expression: &Expression<'_>) -> bool {
        // A class's name is no value, so the checker gives it no type.
        if !self.checked.file().is_standard_library || self.names_type(expression) {
            return false;
        }
        let found = self.checked.types().expression_type(expression);
        let found = found.types.iter().filter(|atomic| !matches!(atomic, TAtomic::Null)).collect::<Vec<_>>();

        matches!(found.as_slice(), [TAtomic::Object(TObject::Named(object))]
            if object.name.as_bytes().eq_ignore_ascii_case(NUMBER))
    }

    fn names_type(&self, expression: &Expression<'_>) -> bool {
        matches!(expression.unparenthesized(), Expression::ConstantAccess(name)
            if matches!(self.checked.names().binding(&name.name), Some(Binding::Class | Binding::TypeParameter { .. })))
    }

    /// `new Number(value)`.
    pub(super) fn new_number(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let [value] = self.number_arguments(expression, arguments)?[..] else {
            return self.refuse(expression, "A `new Number` of other than one value");
        };
        let value = match self.type_of(body, value)? {
            Type::Int => return self.number_value(body, value),
            Type::Text => self.expression(body, value)?,
            _ => return self.refuse(expression, "A number of this type"),
        };
        let made = mir::Expression::Runtime("sharp_decimal_new", Type::Mixed, vec![value]);
        let message = "BcMath\\Number::__construct(): Argument #1 ($num) is not well-formed";

        Ok(number_or_throw(body, made, Exception::Argument, message))
    }

    /// What the member `name` of the number `object` gives, of a property read or a call.
    pub(super) fn number_member(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        name: &[u8],
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let number = self.expression(body, object)?;
        let values = self.number_arguments(expression, arguments)?;
        let call = |symbol, kind, values| mir::Expression::Runtime(symbol, kind, values);
        let omitted = mir::Expression::Int(-1);

        Ok(match (name, values.as_slice()) {
            (b"value", []) if arguments.is_none() => text_of(number),
            (b"scale", []) if arguments.is_none() => call("sharp_decimal_scale", Type::Int, vec![number]),
            (b"compare", [other]) => {
                let other = self.number_value(body, other)?;
                call("sharp_decimal_compare", Type::Int, vec![number, other])
            }
            (b"add" | b"sub" | b"mul", [other]) => {
                let symbol = match name {
                    b"add" => "sharp_decimal_add",
                    b"sub" => "sharp_decimal_sub",
                    _ => "sharp_decimal_mul",
                };
                let other = self.number_value(body, other)?;
                call(symbol, Type::Mixed, vec![number, other])
            }
            (b"div", [other, scale]) => {
                let other = self.number_value(body, other)?;
                let scale = self.expression(body, scale)?;
                let made = call("sharp_decimal_div", Type::Mixed, vec![number, other, scale]);
                number_or_throw(body, made, Exception::DivideByZero, "Division by zero")
            }
            (b"mod", [other, scale @ ..]) if scale.len() <= 1 => {
                let other = self.number_value(body, other)?;
                let scale = match scale {
                    [scale] => self.expression(body, scale)?,
                    _ => omitted,
                };
                let made = call("sharp_decimal_mod", Type::Mixed, vec![number, other, scale]);
                number_or_throw(body, made, Exception::DivideByZero, "Modulo by zero")
            }
            (b"pow", [exponent, scale @ ..]) if scale.len() <= 1 => {
                let exponent = self.expression(body, exponent)?;
                let scale = match scale {
                    [scale] => self.expression(body, scale)?,
                    _ => omitted,
                };
                call("sharp_decimal_pow", Type::Mixed, vec![number, exponent, scale])
            }
            (b"round", [precision, mode]) => {
                let precision = self.expression(body, precision)?;
                let mode = self.expression(body, mode)?;
                call("sharp_decimal_round", Type::Mixed, vec![number, precision, mode])
            }
            _ => return self.refuse(expression, "This member of a `Number`"),
        })
    }

    /// The `int` of the case of `RoundingMode` that `case` names.
    pub(super) fn rounding_mode(
        &self,
        expression: &Expression<'_>,
        case: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        match MODES.iter().position(|mode| *mode == case) {
            Some(mode) => Ok(mir::Expression::Int(mode as i64)),
            None => self.refuse(expression, "This case of `RoundingMode`"),
        }
    }

    fn number_arguments(
        &self,
        expression: &Expression<'_>,
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<Vec<&'program Expression<'program>>, Unsupported> {
        let written = arguments.into_iter().flat_map(|list| list.arguments.iter());
        let values = written.map(|argument| match argument {
            Argument::Positional(argument) if argument.ellipsis.is_none() => Ok(argument.value),
            _ => self.refuse(expression, "A named or spread argument of a `Number`"),
        });

        values.collect()
    }

    /// A number, or an `int` as one.
    fn number_value(&self, body: &mut Body<'_>, value: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, value)?;
        let read = self.expression(body, value)?;

        Ok(match kind {
            Type::Int => mir::Expression::Runtime("sharp_decimal_of", Type::Mixed, vec![read]),
            Type::Mixed if self.holds_number(value) => read,
            _ => return self.refuse(value, "A number of this type"),
        })
    }

    /// Whether the class of the id is one of [`STRUCTS`].
    pub(super) fn holds_number_text(&self, tables: &Tables, id: mir::ClassId) -> bool {
        STRUCTS.iter().any(|class| {
            let instance = Instance { class: class.to_vec(), arguments: Vec::new() };

            tables.classes.get(&instance).is_some_and(|info| info.id == id)
        })
    }

    /// The number of a call of the structs' own `numberOf`, which takes a number's text, where the text is one.
    pub(super) fn number_of_text(&self, name: &[u8], arguments: &[mir::Expression]) -> Option<mir::Expression> {
        match arguments {
            [mir::Expression::Runtime("sharp_decimal_text", _, number)]
                if name == b"numberOf" && self.checked.file().is_standard_library =>
            {
                number.first().cloned()
            }
            _ => None,
        }
    }

    /// The function of the runtime that answers the structs' operator, which compares the two numbers.
    pub(super) fn number_operator(&self, tables: &Tables, made: &Instance, name: &[u8]) -> Option<mir::Expression> {
        if !STRUCTS.contains(&made.class.as_slice()) {
            return None;
        }
        let class = tables.classes.get(made)?.id;
        let number = |at| mir::Expression::Field(Box::new(mir::Expression::Local(mir::Local(at))), class, 0);
        let order = mir::Expression::Runtime("sharp_decimal_compare", Type::Int, vec![number(0), number(1)]);
        match name {
            b"op_Comparison" => Some(order),
            b"op_Equality" => Some(mir::Expression::Binary(
                mir::Binary::Equal,
                Type::Int,
                Box::new(order),
                Box::new(mir::Expression::Int(0)),
            )),
            _ => None,
        }
    }
}

/// The text of the number.
pub(super) fn text_of(number: mir::Expression) -> mir::Expression {
    mir::Expression::Runtime("sharp_decimal_text", Type::Text, vec![number])
}

/// The number that a struct of one is made of, which its constructor takes as a text.
pub(super) fn made_of(value: mir::Expression) -> mir::Expression {
    match value {
        mir::Expression::Boxed(Type::Text, text) => match *text {
            mir::Expression::Runtime("sharp_decimal_text", _, mut number) if number.len() == 1 => number.remove(0),
            text => mir::Expression::Runtime("sharp_decimal_new", Type::Mixed, vec![text]),
        },
        value => value,
    }
}

/// What `made` gives, or the throw of `message` where it gives null.
fn number_or_throw(body: &mut Body<'_>, made: mir::Expression, exception: Exception, message: &str) -> mir::Expression {
    let held = body.temporary(Type::Mixed);
    let message = Box::new(mir::Expression::Text(message.as_bytes().to_vec()));
    let thrown = mir::Expression::Exception(exception, message);
    let none = mir::Expression::IsNull(Box::new(mir::Expression::Assign(held, Box::new(made))));

    mir::Expression::Conditional(
        Box::new(none),
        Box::new(mir::Expression::Throw(Box::new(thrown), Type::Mixed)),
        Box::new(mir::Expression::Local(held)),
    )
}
