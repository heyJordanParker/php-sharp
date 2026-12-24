//! The PHP functions and constants `global.name` reaches: a function is a direct call of sharp/runtime's function, with
//! the types the standard library declares, and a constant is its value.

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
        _ => return None,
    };

    Some(Builtin { symbol, parameters, returns })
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
