use mago_syntax::dialect::Dialect;
use mago_word::Word;

use crate::ttype::atomic::TAtomic;
use crate::ttype::template::TemplateBound;
use crate::ttype::union::TUnion;

mod callable_comparator;
mod class_string_comparator;
mod derived_comparator;
mod generic_comparator;
mod integer_comparator;
mod iterable_comparator;
mod resource_comparator;
mod scalar_comparator;

pub(super) mod array_comparator;
pub(super) mod object_comparator;

pub mod atomic_comparator;
pub mod union_comparator;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComparisonResult {
    pub type_coerced: Option<bool>,
    pub type_coerced_from_nested_mixed: Option<bool>,
    pub type_coerced_from_as_mixed: Option<bool>,
    pub replacement_union_type: Option<TUnion>,
    pub replacement_atomic_type: Option<TAtomic>,
    pub type_variable_lower_bounds: Vec<(Word, TemplateBound)>,
    pub type_variable_upper_bounds: Vec<(Word, TemplateBound)>,
    /// Whether the comparison follows PHP#'s rules, set for a `.sharp` file: a `nonnull` container refuses a value that
    /// may be null, as PHP#'s `Any` does, a `float` container refuses an `int`, and a type parameter is opaque, as C#'s
    /// `T` is, so it takes only itself or `never`, and passes only as itself, as `Any?`, or as a type that holds its
    /// whole bound, such as a class its bound reaches or the `int` that `is int n` narrows it to. A PHP file keeps
    /// upstream's rules, which let any `mixed` into `nonnull`, an `int` into a `float`, and any value into a template
    /// bounded by `mixed`.
    pub sharp_rules: bool,
    /// Whether a failed comparison refused an `int` only because a `float` was expected, under `sharp_rules`.
    pub int_for_float: bool,
    /// Whether an `Async` goes into `mixed`, as the argument of the PHP built-in `is_int` the PHP of an `is` test reads
    /// its value with, which no source the user wrote calls.
    pub async_fits_mixed: bool,
    /// Whether a function that gives an `Async` goes into a function type, as into a plain PHP function's `callable` or
    /// `Closure` parameter, whose call runs it to its end and gives the callee its result.
    pub async_fits_function_result: bool,
}

impl ComparisonResult {
    /// A result whose comparison follows PHP's rules. A comparison of a file's code follows its dialect's, through
    /// [`Self::for_dialect`].
    #[must_use]
    #[expect(clippy::new_without_default, reason = "no default rules: each comparison names PHP's or its dialect's")]
    pub fn new() -> Self {
        Self {
            type_coerced: None,
            type_coerced_from_nested_mixed: None,
            type_coerced_from_as_mixed: None,
            replacement_union_type: None,
            replacement_atomic_type: None,
            type_variable_lower_bounds: vec![],
            type_variable_upper_bounds: vec![],
            sharp_rules: false,
            int_for_float: false,
            async_fits_mixed: false,
            async_fits_function_result: false,
        }
    }

    /// A result whose comparison follows the rules of `dialect`.
    #[must_use]
    pub fn for_dialect(dialect: Dialect) -> Self {
        Self { sharp_rules: dialect.is_sharp(), ..Self::new() }
    }

    /// An empty result for a comparison nested in this one, which follows the same rules, a plain PHP function's
    /// function type taking a function that gives an `Async` included.
    #[must_use]
    pub fn nested(&self) -> Self {
        Self {
            sharp_rules: self.sharp_rules,
            async_fits_function_result: self.async_fits_function_result,
            ..Self::new()
        }
    }
}
