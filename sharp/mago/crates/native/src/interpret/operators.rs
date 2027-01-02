//! PHP's operators that only a text's values of any type run: the bit operators, the shifts, `**` and `<=>`.

use sharp_runtime::compiled;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::value::Text;

use super::Fault;
use crate::mir::Binary;
use crate::mir::MixedOperator;

pub(super) fn operate(operator: Binary, one: &Mixed, two: &Mixed) -> Result<Mixed, Fault> {
    let numbered = match operator {
        Binary::BitwiseAnd => MixedOperator::BitwiseAnd,
        Binary::BitwiseOr => MixedOperator::BitwiseOr,
        Binary::BitwiseXor => MixedOperator::BitwiseXor,
        Binary::ShiftLeft => MixedOperator::ShiftLeft,
        Binary::ShiftRight => MixedOperator::ShiftRight,
        Binary::Power => MixedOperator::Power,
        Binary::Compare if ordered(one, two) => MixedOperator::Compare,
        _ => return Err(Fault::Form),
    };

    Ok(compiled::operator(numbered as u64, one, two))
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
