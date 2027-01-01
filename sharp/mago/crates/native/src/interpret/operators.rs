//! PHP's operators that only a text's values of any type run: the bit operators, the shifts, `**` and `<=>`.

use sharp_runtime::compiled;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::value::Text;

use super::Fault;
use crate::mir::Binary;

/// `*`, as compiled code numbers it, which gives any value the number PHP reads it as when the other side is 1.
const MULTIPLY: u64 = 2;
/// `<=>`, as compiled code numbers it.
const COMPARE: u64 = 19;

pub(super) fn operate(operator: Binary, one: &Mixed, two: &Mixed) -> Result<Mixed, Fault> {
    if operator == Binary::Compare {
        if !ordered(one, two) {
            return Err(Fault::Form);
        }

        return Ok(compiled::operator(COMPARE, one, two));
    }
    // `&`, `|` and `^` read two `string`s byte by byte, and every other operator here reads numbers.
    let bytewise = matches!(
        (operator, one, two),
        (Binary::BitwiseAnd | Binary::BitwiseOr | Binary::BitwiseXor, Mixed::String(_), Mixed::String(_))
    );
    if !bytewise && (compiled::no_number(one) || compiled::no_number(two)) {
        let sign = match operator {
            Binary::Power => "**",
            Binary::BitwiseAnd => "&",
            Binary::BitwiseOr => "|",
            Binary::BitwiseXor => "^",
            Binary::ShiftLeft => "<<",
            _ => ">>",
        };
        let why =
            format!("Unsupported operand types: {} {sign} {}", names::operand_name(one), names::operand_name(two));

        return Err(raised(b"TypeError", &why));
    }
    if operator == Binary::Power {
        return Ok(power(one, two));
    }
    if let (Mixed::String(one), Mixed::String(two)) = (one, two)
        && matches!(operator, Binary::BitwiseAnd | Binary::BitwiseOr | Binary::BitwiseXor)
    {
        return Ok(Mixed::String(Text::new(bytes(operator, one, two))));
    }
    let (one, two) = (compiled::int(one), compiled::int(two));
    Ok(Mixed::Int(match operator {
        Binary::BitwiseAnd => one & two,
        Binary::BitwiseOr => one | two,
        Binary::BitwiseXor => one ^ two,
        _ if two < 0 => return Err(raised(b"ArithmeticError", "Bit shift by negative number")),
        Binary::ShiftLeft => u32::try_from(two).ok().and_then(|by| one.checked_shl(by)).unwrap_or(0),
        _ => one >> two.min(63),
    }))
}

/// `~` of a value of any type.
pub(super) fn not(value: &Mixed) -> Result<Mixed, Fault> {
    match value {
        Mixed::String(text) => Ok(Mixed::String(Text::new(text.iter().map(|byte| !byte).collect()))),
        Mixed::Int(_) | Mixed::Float(_) => Ok(Mixed::Int(!compiled::int(value))),
        _ => {
            let why = format!("Cannot perform bitwise not on {}", names::type_name(value));

            Err(raised(b"TypeError", &why))
        }
    }
}

/// The error PHP throws, where the program has its class compiled.
fn raised(class: &[u8], why: &str) -> Fault {
    if names::raise(class, why) { Fault::Thrown } else { Fault::Uncatchable }
}

/// The operator on each byte: `|` keeps the rest of the longer `string`, and `&` and `^` end with the shorter one.
fn bytes(operator: Binary, one: &[u8], two: &[u8]) -> Vec<u8> {
    let (long, short) = if one.len() >= two.len() { (one, two) } else { (two, one) };
    let mut out: Vec<u8> = long
        .iter()
        .zip(short)
        .map(|(one, two)| match operator {
            Binary::BitwiseAnd => one & two,
            Binary::BitwiseOr => one | two,
            _ => one ^ two,
        })
        .collect();
    if operator == Binary::BitwiseOr {
        out.extend_from_slice(long.get(short.len()..).unwrap_or_default());
    }

    out
}

/// `**`, which gives an `int` for two of them while the result fits one, and a `float` otherwise.
fn power(one: &Mixed, two: &Mixed) -> Mixed {
    let number = |value: &Mixed| compiled::operator(MULTIPLY, value, &Mixed::Int(1));
    let float = |value: &Mixed| match value {
        Mixed::Float(float) => *float,
        other => compiled::int(other) as f64,
    };
    let (one, two) = (number(one), number(two));
    if let (Mixed::Int(one), Mixed::Int(two)) = (&one, &two)
        && let Some(exact) = u32::try_from(*two).ok().and_then(|two| one.checked_pow(two))
    {
        return Mixed::Int(exact);
    }

    Mixed::Float(float(&one).powf(float(&two)))
}

/// Whether the runtime orders the two values, where PHP's order of an object or an array beside another type is not one
/// of them yet.
fn ordered(one: &Mixed, two: &Mixed) -> bool {
    match (one, two) {
        (Mixed::Array(_), Mixed::Array(_) | Mixed::String(_) | Mixed::Int(_) | Mixed::Float(_))
        | (Mixed::String(_) | Mixed::Int(_) | Mixed::Float(_), Mixed::Array(_))
        | (Mixed::Object(_), Mixed::Object(_))
        | (Mixed::Null | Mixed::Bool(_), _)
        | (_, Mixed::Null | Mixed::Bool(_)) => true,
        _ => !compiled::refuses(one) && !compiled::refuses(two),
    }
}
