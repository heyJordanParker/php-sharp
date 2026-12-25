use mago_codex::ttype::union::TUnion;
use mago_names::DATE;
use mago_names::DECIMAL;
use mago_names::INSTANT;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;
use crate::utils::names::display_sharp_type;

/// Reports the type argument `value` of a call of `member`, a method that `[ColumnType]` marks, when it is no type a
/// database column holds: `int`, `float`, `bool`, `string`, `Instant`, `Date`, `Decimal`, `JsonValue` for JSON, a
/// backed enum, or one of them with `?`. A type parameter is the caller's to bound.
pub(crate) fn check_column_type_argument(context: &mut Context<'_, '_>, member: &str, value: &TUnion, span: Span) {
    if value.has_template_types() || value.is_mixed() {
        return;
    }
    let bare = if value.is_nullable() { value.to_non_nullable() } else { value.clone() };
    if bare.is_int() || bare.is_string() || bare.is_float() || bare.is_bool() {
        return;
    }
    let codebase = context.codebase;
    let holds =
        bare.get_single_named_object().and_then(|named| codebase.get_class_like(named.name)).is_some_and(|class| {
            class.enum_type.is_some()
                || [INSTANT, DATE, DECIMAL, "Sharp\\Encoding\\JsonValue"]
                    .iter()
                    .any(|name| codebase.class_key(class.name) == codebase.class_key(word(name)))
        });
    if holds {
        return;
    }

    context.collector.report_with_code(
        IssueCode::InvalidTemplateParameter,
        Issue::error(format!(
            "`{member}<T>` takes a column type: int, float, bool, string, Instant, Date, Decimal, JsonValue or a backed enum, each with `?`. `{}` is none of them.",
            display_sharp_type(context, value)
        ))
        .with_annotation(Annotation::primary(span).with_message("Called here.")),
    );
}
