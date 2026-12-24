//! The functions and constants of PHP, which `global.name` reaches, and the natives of `Internal.name`: a function is a
//! direct call of sharp/runtime's function, with the types the standard library declares, and a constant is its value.

use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Type;

/// A function of sharp/runtime.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Builtin {
    pub symbol: &'static str,
    pub parameters: &'static [Type],
    pub returns: Type,
}

pub(crate) fn function(name: &[u8]) -> Option<Builtin> {
    const FLOAT: &[Type] = &[Type::Float];
    const TEXT: &[Type] = &[Type::Text];
    const TEXTS: &[Type] = &[Type::Text, Type::Text];
    const INTS: &[Type] = &[Type::List(Element::Word)];
    let (symbol, parameters, returns): (_, &[Type], _) = match name {
        b"abs" => ("sharp_abs_float", FLOAT, Type::Float),
        b"acos" => ("sharp_acos", FLOAT, Type::Float),
        b"asin" => ("sharp_asin", FLOAT, Type::Float),
        b"atan" => ("sharp_atan", FLOAT, Type::Float),
        b"atan2" => ("sharp_atan2", &[Type::Float, Type::Float], Type::Float),
        b"ceil" => ("sharp_ceil", FLOAT, Type::Float),
        b"cos" => ("sharp_cos", FLOAT, Type::Float),
        b"exp" => ("sharp_exp", FLOAT, Type::Float),
        b"floor" => ("sharp_floor", FLOAT, Type::Float),
        b"is_finite" => ("sharp_is_finite", FLOAT, Type::Bool),
        b"is_nan" => ("sharp_is_nan", FLOAT, Type::Bool),
        b"log" => ("sharp_log", FLOAT, Type::Float),
        b"log10" => ("sharp_log10", FLOAT, Type::Float),
        b"round" => ("sharp_round", &[Type::Float, Type::Int], Type::Float),
        b"sin" => ("sharp_sin", FLOAT, Type::Float),
        b"sqrt" => ("sharp_sqrt", FLOAT, Type::Float),
        b"tan" => ("sharp_tan", FLOAT, Type::Float),
        b"base64_encode" => ("sharp_base64_encode", TEXT, Type::Text),
        b"bin2hex" => ("sharp_bin2hex", TEXT, Type::Text),
        b"crc32" => ("sharp_crc32", TEXT, Type::Int),
        b"intval" => ("sharp_intval", TEXT, Type::Int),
        // Only the standard library names them, with lists that hold a value.
        b"max" => ("sharp_max", INTS, Type::Int),
        b"min" => ("sharp_min", INTS, Type::Int),
        b"is_numeric" => ("sharp_is_numeric", TEXT, Type::Bool),
        b"ord" => ("sharp_ord", TEXT, Type::Int),
        b"rawurldecode" => ("sharp_rawurldecode", TEXT, Type::Text),
        b"rawurlencode" => ("sharp_rawurlencode", TEXT, Type::Text),
        b"str_contains" => ("sharp_str_contains", TEXTS, Type::Bool),
        b"str_ends_with" => ("sharp_str_ends_with", TEXTS, Type::Bool),
        b"str_starts_with" => ("sharp_str_starts_with", TEXTS, Type::Bool),
        b"strlen" => ("sharp_strlen", TEXT, Type::Int),
        b"strtolower" => ("sharp_strtolower", TEXT, Type::Text),
        b"strtoupper" => ("sharp_strtoupper", TEXT, Type::Text),
        b"ucfirst" => ("sharp_ucfirst", TEXT, Type::Text),
        _ => return None,
    };

    Some(Builtin { symbol, parameters, returns })
}

/// The function of `Internal.name`.
pub(crate) fn internal(name: &[u8]) -> Option<Builtin> {
    match name {
        b"processorCount" => Some(Builtin { symbol: "sharp_processor_count", parameters: &[], returns: Type::Int }),
        b"text" => Some(Builtin { symbol: "sharp_text_of_bytes", parameters: &[Type::Text], returns: Type::Text }),
        b"header" => {
            Some(Builtin { symbol: "sharp_header", parameters: &[Type::Mixed, Type::Text], returns: Type::Text })
        }
        _ => None,
    }
}

pub(crate) fn constant(name: &[u8]) -> Option<Expression> {
    Some(match name {
        b"M_PI" => Expression::Float(std::f64::consts::PI),
        b"M_E" => Expression::Float(std::f64::consts::E),
        b"PHP_INT_MAX" => Expression::Int(i64::MAX),
        b"PHP_INT_MIN" => Expression::Int(i64::MIN),
        _ => return None,
    })
}
