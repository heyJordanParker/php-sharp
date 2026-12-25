//! Spec section 34: an `async` method's call gives an `Async<T>` that runs nothing until it is awaited, and `await`
//! gives its `T`.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::function_like::FunctionLikeKind;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::combine_union_types;
use mago_codex::ttype::combiner::CombinerOptions;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::comparator::union_comparator::is_contained_by;
use mago_codex::ttype::get_int;
use mago_codex::ttype::get_int_or_float;
use mago_codex::ttype::get_list;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::get_string;
use mago_codex::ttype::union::TUnion;
use mago_names::MIGRATION;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::UnaryPrefix;
use mago_text_edit::TextEdit;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::utils::expression::get_direct_variable_id;
use crate::utils::names::display_class_like_name;
use crate::utils::names::display_type;

const ASYNC: &str = "Sharp\\Async";

/// The `Async<T>` a call of an `async` method that returns `value` gives.
pub(crate) fn async_of(value: TUnion) -> TUnion {
    // An `async` method that returns an `Async` runs it to its end, so its call gives that one `Async`, not an `Async`
    // of it.
    if let [TAtomic::Object(TObject::Named(named))] = value.types.as_ref()
        && named.name.as_bytes().eq_ignore_ascii_case(ASYNC.as_bytes())
    {
        return value;
    }
    let named = TNamedObject::new_with_type_parameters(word(ASYNC), Some(vec![value]));

    TUnion::from_atomic(TAtomic::Object(TObject::Named(named)))
}

/// `value` as plain PHP sees it, spec section 34: plain PHP's call of an `async` member runs it to its end, so each
/// `Async<T>` in it, a function's result's included, is its `T`.
pub(crate) fn as_run_to_end(value: &TUnion) -> TUnion {
    let types: Vec<TAtomic> = value
        .types
        .iter()
        .flat_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) if named.name.as_bytes().eq_ignore_ascii_case(ASYNC.as_bytes()) => {
                match named.get_type_parameters() {
                    Some([inner]) => as_run_to_end(inner).types.to_vec(),
                    _ => vec![atomic.clone()],
                }
            }
            TAtomic::Callable(mago_codex::ttype::atomic::callable::TCallable::Signature(signature)) => {
                let result = signature.get_return_type().map(|result| std::sync::Arc::new(as_run_to_end(result)));
                let signature = signature.clone().with_return_type(result);
                vec![TAtomic::Callable(mago_codex::ttype::atomic::callable::TCallable::Signature(signature))]
            }
            _ => vec![atomic.clone()],
        })
        .collect();

    TUnion::from_vec(types)
}

/// Whether `parameter` takes any value, as `mixed` or an unbounded generic parameter does, so an `Async<T>` passed to it
/// is taken where its value was meant.
pub(crate) fn takes_any_value(parameter: &TUnion) -> bool {
    parameter.types.iter().all(|atomic| match atomic {
        TAtomic::Mixed(_) => true,
        TAtomic::GenericParameter(generic) => generic.constraint.is_mixed(),
        _ => false,
    })
}

/// The value `await` gives for `awaited`: the union of the `T` of each `Async<T>` it holds, and `None` when a part of it
/// is no `Async`.
pub(crate) fn async_value(codebase: &CodebaseMetadata, awaited: &TUnion) -> Option<TUnion> {
    let mut value: Option<TUnion> = None;
    for atomic in awaited.types.iter() {
        let TAtomic::Object(TObject::Named(named)) = atomic else {
            return None;
        };
        if !named.get_name().as_bytes().eq_ignore_ascii_case(ASYNC.as_bytes()) {
            return None;
        }
        let [inner] = named.get_type_parameters()? else {
            return None;
        };

        value = Some(match value {
            Some(existing) => combine_union_types(&existing, inner, codebase, CombinerOptions::default()),
            None => inner.clone(),
        });
    }

    value
}

/// The value `await` would give for `given`, an `Async<T>?` as an async call behind `?.` gives: the `T` of its `Async`
/// parts, when every part but its `null` is one. It holds an `Async` wherever its receiver exists, so nothing may drop
/// it, and nothing may await it before a null check.
pub(crate) fn nullable_async_value(codebase: &CodebaseMetadata, given: &TUnion) -> Option<TUnion> {
    if !given.types.iter().any(TAtomic::is_null) {
        return None;
    }
    let asyncs: Vec<TAtomic> = given.types.iter().filter(|atomic| !atomic.is_null()).cloned().collect();
    if asyncs.is_empty() {
        return None;
    }

    async_value(codebase, &TUnion::from_vec(asyncs))
}

/// The null check that runs `value`, an async call behind `?.`, as
/// `` `const item = this.items.find(1); if (item != null) { await item.delete(); }` ``, its local named for the
/// receiver's class, and `None` when `value` is no method call behind `?.`.
fn null_check(
    context: &Context<'_, '_>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    value: &mago_syntax::cst::Expression<'_>,
) -> Option<String> {
    use mago_syntax::cst::Call;
    use mago_syntax::cst::Expression;

    let Expression::Call(Call::NullSafeMethod(call)) = value.unparenthesized() else {
        return None;
    };
    let receiver = text(context, call.object.span());
    let class = artifacts.get_expression_type(call.object).and_then(|received| {
        received.types.iter().find_map(|atomic| match atomic {
            TAtomic::Object(TObject::Named(named)) => Some(named.get_name()),
            _ => None,
        })
    });
    let local = class
        .and_then(|class| class.as_str()?.rsplit('\\').next().map(str::to_owned))
        .and_then(|short| {
            let mut letters = short.chars();
            letters.next().map(|first| first.to_lowercase().chain(letters).collect::<String>())
        })
        .unwrap_or_else(|| "value".to_owned());
    let selected =
        text(context, Span::new(call.method.span().file_id, call.method.span().start, call.argument_list.span().end));

    Some(format!("`const {local} = {receiver}; if ({local} != null) {{ await {local}.{selected}; }}`"))
}

/// Analyzes `await operand`, whose operand has the type `operand_type`, and gives the type of the whole expression.
pub(crate) fn analyze_await<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    unary: &UnaryPrefix<'arena>,
    operand_type: Option<&TUnion>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
) -> TUnion {
    let Some(operand_type) = operand_type else {
        return get_mixed();
    };
    let Some(value) = async_value(context.codebase, operand_type) else {
        match null_check(context, artifacts, unary.operand)
            .filter(|_| nullable_async_value(context.codebase, operand_type).is_some())
        {
            Some(check) => report_await_of_a_nullable_async(context, unary, operand_type, &check),
            None => report_await_of_a_value(context, unary, operand_type),
        }

        return operand_type.clone();
    };

    let awaited = text(context, unary.operand.span());
    match block_context.scope.get_function_like() {
        Some(function) if function.is_async => {}
        Some(function)
            if function.kind == FunctionLikeKind::Method
                && function.method_metadata.as_ref().is_some_and(|method| method.is_constructor) =>
        {
            report_await_in_constructor(context, unary, block_context, &awaited);
        }
        Some(function) if function.kind == FunctionLikeKind::Method => {
            if overrides_plain_php(context, block_context, function) {
                report_await_in_plain_php_method(context, unary, block_context, function);
            } else {
                report_await_outside_async(context, unary.span(), function);
            }
        }
        None if block_context.scope.get_property_hook().is_some() => {
            report_await_in_property(context, unary, block_context);
        }
        Some(lambda) => report_await_in_lambda(context, unary, lambda),
        None => {}
    }
    report_second_await(context, block_context, unary);

    value
}

fn report_await_of_a_value(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>, awaited: &TUnion) {
    let operand = text(context, unary.operand.span());
    let found = display_type(context, awaited);
    let article = if found.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    let issue = Issue::error(format!(
        "`{operand}` is {article} {found}, not an Async, so there is nothing to await. Remove the `await`."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` has nothing to wait for."));
    let removed = Span::new(unary.operator.span().file_id, unary.operator.span().start, unary.operand.span().start);

    context.collector.propose_with_code(IssueCode::AwaitOfValue, issue, |edits| {
        edits.push(TextEdit::delete(removed));
    });
}

/// Reports the `await` of `awaited`, an `Async<T>?` an async call behind `?.` gives, with `check`, the null check that runs
/// the call.
fn report_await_of_a_nullable_async(
    context: &mut Context<'_, '_>,
    unary: &UnaryPrefix<'_>,
    awaited: &TUnion,
    check: &str,
) {
    let operand = text(context, unary.operand.span());
    let found = display_type(context, awaited);
    let issue = Issue::error(format!(
        "`{operand}` is an {found}, which holds nothing to await when its receiver is null. Run it behind a null check: {check}."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` reads a value that may be null."));

    context.collector.report_with_code(IssueCode::AwaitOfValue, issue);
}

/// Reports the `await`, or the `await emit`, at `span` in `method`, which isn't async, with the fix that declares it
/// `async`.
pub(crate) fn report_await_outside_async(context: &mut Context<'_, '_>, span: Span, method: &FunctionLikeMetadata) {
    let line = context.source_file.line_number(span.start.offset) + 1;
    let name = method.original_name;
    let Some((declaration, insert_at)) = async_declaration(context, method) else {
        return;
    };
    let issue = Issue::error(format!("`{name}` awaits on line {line}, so it's async. Declare it `{declaration}`."))
        .with_annotation(Annotation::primary(span).with_message("This `await` is in a method that isn't async."));

    context.collector.propose_with_code(IssueCode::AwaitOutsideAsync, issue, |edits| {
        edits.push(TextEdit::insert(insert_at, "async "));
    });
}

fn class_name(context: &Context<'_, '_>, block_context: &BlockContext<'_>) -> String {
    block_context
        .scope
        .get_class_like()
        .map(|class| {
            display_class_like_name(context, class.original_name)
                .as_str_lossy()
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .unwrap_or_default()
}

fn report_await_in_constructor(
    context: &mut Context<'_, '_>,
    unary: &UnaryPrefix<'_>,
    block_context: &BlockContext<'_>,
    awaited: &str,
) {
    let class = class_name(context, block_context);
    let call = awaited.strip_suffix(')').and_then(|call| call.split('(').next()).unwrap_or(awaited);
    let issue = Issue::error(format!(
        "`{class}`'s constructor awaits `{call}`. A constructor can't wait: load the value in an `async static {class} load(…)` and pass it to the constructor."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` is in a constructor."));

    context.collector.report_with_code(IssueCode::AwaitOutsideAsync, issue);
}

fn report_await_in_property(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>, block_context: &BlockContext<'_>) {
    let class = class_name(context, block_context);
    let Some((property, hook)) = block_context.scope.get_property_hook() else {
        return;
    };
    let property = property.as_str().unwrap_or_default().trim_start_matches('$');
    let accessor = if hook.name.as_bytes().eq_ignore_ascii_case(b"set") { "set" } else { "get" };
    let issue = Issue::error(format!(
        "`{class}.{property}` awaits in its `{accessor}`. A property can't wait: make it the async method `{property}()`."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` is in a property."));

    context.collector.report_with_code(IssueCode::AwaitOutsideAsync, issue);
}

/// Reports the `await` in `method`, which implements or overrides a method of plain PHP, with the fix that declares it
/// `async`: plain PHP's call of an `async` method runs it to its end, spec section 34.
fn report_await_in_plain_php_method(
    context: &mut Context<'_, '_>,
    unary: &UnaryPrefix<'_>,
    block_context: &BlockContext<'_>,
    method: &FunctionLikeMetadata,
) {
    let class = class_name(context, block_context);
    let name = method.original_name;
    let Some((declaration, insert_at)) = async_declaration(context, method) else {
        return;
    };
    let name_text = name.as_str().unwrap_or_default();
    let signature = match declaration.find(&format!("{name_text}(")) {
        Some(at) => format!("{}{name_text}(…)", &declaration[..at]),
        None => declaration,
    };
    let issue = Issue::error(format!("`{class}.{name}` awaits, so it is async. Declare it `{signature}`."))
        .with_annotation(
            Annotation::primary(unary.span()).with_message("This `await` is in a method that isn't async."),
        );

    context.collector.propose_with_code(IssueCode::AwaitOutsideAsync, issue, |edits| {
        edits.push(TextEdit::insert(insert_at, "async "));
    });
}

/// Whether `method` implements a method of a plain PHP interface, or overrides one of a plain PHP parent class, which
/// plain PHP calls.
pub(crate) fn overrides_plain_php(
    context: &Context<'_, '_>,
    block_context: &BlockContext<'_>,
    method: &FunctionLikeMetadata,
) -> bool {
    let Some(class) = block_context.scope.get_class_like() else {
        return false;
    };

    class.all_parent_interfaces.iter().chain(class.all_parent_classes.iter()).any(|name| {
        context
            .codebase
            .get_class_like(*name)
            .is_some_and(|parent| !parent.flags.is_sharp() && parent.methods.contains(&method.name))
    })
}

/// Reports the `await` in `lambda`, which isn't `async`, with the fix that writes `async` before it.
fn report_await_in_lambda(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>, lambda: &FunctionLikeMetadata) {
    report_wait_in_lambda(context, unary.span(), lambda);
}

/// Reports the `await` or awaited `emit` at `span` in `lambda`, which isn't `async`, with the fix that writes `async`
/// before it.
pub(crate) fn report_wait_in_lambda(context: &mut Context<'_, '_>, span: Span, lambda: &FunctionLikeMetadata) {
    let issue = Issue::error("This lambda awaits. Write `async` before it.")
        .with_annotation(Annotation::primary(span).with_message("This `await` is in a lambda that isn't async."));

    context.collector.propose_with_code(IssueCode::AwaitOutsideAsync, issue, |edits| {
        edits.push(TextEdit::insert(lambda.span.start.offset, "async "));
    });
}

fn report_second_await<'ctx>(
    context: &mut Context<'ctx, '_>,
    block_context: &mut BlockContext<'ctx>,
    unary: &UnaryPrefix<'_>,
) {
    let Some(variable) = get_direct_variable_id(unary.operand, context.resolved_names) else {
        return;
    };
    let assigned = block_context.assigned_variable_ids.get(&variable).copied();
    let line = context.source_file.line_number(unary.span().start.offset) + 1;
    if let Some((first, earlier)) = block_context.awaited_variable_ids.insert(variable, (line, assigned))
        && earlier == assigned
    {
        let name = text(context, unary.operand.span());
        let issue = Issue::error(format!(
            "`{name}` is awaited on line {first} and again on line {line}, and an Async runs once. Keep the first result in a const and read the const."
        ))
        .with_annotation(Annotation::primary(unary.span()).with_message("This `Async` has run."));

        context.collector.report_with_code(IssueCode::AsyncAwaitedTwice, issue);
    }
}

/// The declaration of `method` as the first error writes it, with `async` before its return type, and where `async` goes.
fn async_declaration(context: &Context<'_, '_>, method: &FunctionLikeMetadata) -> Option<(String, u32)> {
    let name_span = method.name_span?;
    let returned = method.return_type_declaration_metadata.as_ref()?.span;
    let contents = context.source_file.sharp_source();
    let mut depth = 0u32;
    let mut end = name_span.end.offset as usize;
    for (offset, byte) in contents.iter().enumerate().skip(name_span.end.offset as usize) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = offset + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let start = method.span.start.offset as usize;
    let at = returned.start.offset as usize;
    let before = String::from_utf8_lossy(contents.get(start..at)?);
    let after = String::from_utf8_lossy(contents.get(at..end)?);

    Some((format!("{}async {after}", before.trim_start()), returned.start.offset))
}

/// Whether the statement is in the `up` of a migration written before `up` took a `MigrationBuilder`, whose `Database`
/// parameter the migration's own fix replaces: its `database.execute(x)` becomes `schema.sql(x)`, which takes no `await`.
pub(crate) fn in_old_migration_up(context: &Context<'_, '_>, block_context: &BlockContext<'_>) -> bool {
    let Some(function) = block_context.scope.get_function_like() else {
        return false;
    };
    let Some(class) = block_context.scope.get_class_like() else {
        return false;
    };
    if function.kind != FunctionLikeKind::Method
        || function.original_name.as_str_lossy() != "up"
        || !context.codebase.class_extends(class.name, word(MIGRATION))
    {
        return false;
    }
    function.parameters.first().is_some_and(|parameter| {
        let written = text(context, parameter.span);
        let written = written.trim_start();

        written.starts_with("Database ") || written.starts_with("Sharp.Data.Database ")
    })
}

pub(crate) fn text(context: &Context<'_, '_>, span: Span) -> String {
    let contents = context.source_file.sharp_source();

    String::from_utf8_lossy(contents.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default())
        .into_owned()
}

/// The method an `Async<T>` expression is written in, as the errors about it name it.
#[derive(Clone)]
pub(crate) enum Within {
    /// A method, whether it is `async`, and its declaration with `async` written and where `async` goes.
    Method { name: String, is_async: bool, declaration: Option<(String, u32)> },
    /// A lambda, which has no declaration to fix.
    Lambda,
}

/// An expression of the type `Async<T>`, by its span, which an error at that span explains as the missing `await`.
#[derive(Clone)]
pub(crate) struct AsyncRead {
    pub(crate) origin: Span,
    pub(crate) call: String,
    pub(crate) compound: bool,
    pub(crate) value: String,
    pub(crate) value_type: TUnion,
    /// The read is an array's value or the array an index reads, so what it gives is not the whole type wanted.
    pub(crate) element: bool,
    pub(crate) within: Within,
    pub(crate) from_variable: bool,
    /// The read is another span's, as a template part's is its value's, so a count of reads counts it once.
    pub(crate) alias: bool,
}

/// The spans of `expression`'s parts that each give the whole its value or part of it: a conditional's two arms, a
/// `match`'s arms, an array's values, or each operand of a chain of `??`.
fn value_parts(expression: &mago_syntax::cst::Expression<'_>) -> Vec<Span> {
    use mago_syntax::cst::ArrayElement;
    use mago_syntax::cst::Expression;
    use mago_syntax::cst::MatchArm;

    match expression.unparenthesized() {
        Expression::Conditional(conditional) => {
            conditional.then.into_iter().chain([conditional.r#else]).map(|arm| arm.span()).collect()
        }
        Expression::Match(matched) => matched
            .arms
            .iter()
            .map(|arm| match arm {
                MatchArm::Expression(arm) => arm.expression.span(),
                MatchArm::Default(arm) => arm.expression.span(),
            })
            .collect(),
        Expression::Array(array) => array
            .elements
            .iter()
            .filter_map(|element| match element {
                ArrayElement::Value(element) => Some(element.value.span()),
                ArrayElement::KeyValue(element) => Some(element.value.span()),
                _ => None,
            })
            .collect(),
        Expression::Binary(binary) if binary.operator.is_null_coalesce() => {
            let mut parts = vec![binary.lhs.span()];
            let rest = value_parts(binary.rhs);
            if rest.is_empty() {
                parts.push(binary.rhs.span())
            } else {
                parts.extend(rest)
            }

            parts
        }
        _ => Vec::new(),
    }
}

/// A `List<Async<T>>` read where a value is needed, as a `List` method's lambda that calls an async method gives one.
pub(crate) struct AsyncListRead {
    pub(crate) list: String,
    pub(crate) value: String,
    pub(crate) value_type: TUnion,
    /// The edits that turn the `list.map(lambda)` into a loop that awaits each call in turn, as the `map` ran them.
    pub(crate) awaited_in_turn: Option<Vec<TextEdit>>,
}

/// The edits that turn `expression`, a `list.map(lambda)` whose one-parameter arrow lambda gives an `Async<value>`, into
/// a loop before its statement that awaits each call in turn and adds its value to `results`, which then takes the
/// expression's place: `List<value> results = []; for (const item of list) { results.add(await …); }`.
fn awaited_in_turn(
    context: &Context<'_, '_>,
    expression: &mago_syntax::cst::Expression<'_>,
    element: &TUnion,
    value: &str,
) -> Option<Vec<TextEdit>> {
    use mago_syntax::cst::Call;
    use mago_syntax::cst::ClassLikeMemberSelector;
    use mago_syntax::cst::Expression;

    let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
        return None;
    };
    let ClassLikeMemberSelector::Identifier(method) = &call.method else {
        return None;
    };
    let arguments: Vec<_> = call.argument_list.arguments.iter().collect();
    let ([argument], b"map") = (arguments.as_slice(), method.value) else {
        return None;
    };
    let Expression::ArrowFunction(lambda) = argument.value().unparenthesized() else {
        return None;
    };
    let parameters: Vec<_> = lambda.parameter_list.parameters.iter().collect();
    let [parameter] = parameters.as_slice() else {
        return None;
    };
    let named = element.types.iter().filter_map(|atomic| match atomic {
        TAtomic::Object(TObject::Named(named)) => Some(named.name),
        _ => None,
    });
    let named: Vec<_> = named.collect();
    let imports = named
        .iter()
        .filter_map(|class| crate::utils::names::display_missing_imports(context, [*class]))
        .map(|sentence| import_line(context, &sentence))
        .collect::<Option<Vec<TextEdit>>>()?;
    let short;
    let value = match (imports.is_empty(), named.as_slice(), element.types.len()) {
        (false, [class], 1) => {
            let name = context.codebase.get_class_like(*class).map_or(*class, |class| class.original_name);
            short = String::from_utf8_lossy(name.as_bytes().rsplit(|byte| *byte == b'\\').next()?).into_owned();
            short.as_str()
        }
        (false, _, _) => return None,
        (true, _, _) => value,
    };
    let enclosing = context.statement_span();
    if enclosing.start.offset > expression.span().start.offset || enclosing.end.offset < expression.span().end.offset {
        return None;
    }
    let statement = enclosing.start.offset as usize;
    let contents = context.source_file.sharp_source();
    let line = contents.get(..statement)?.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    let indent = String::from_utf8_lossy(contents.get(line..statement)?).into_owned();
    if !indent.chars().all(char::is_whitespace) {
        return None;
    }
    let item = text(context, parameter.variable.span());
    let list = text(context, call.object.span());
    let body = text(context, lambda.expression.span());
    let added = if lambda.r#async.is_some() { body } else { format!("await {body}") };
    let looped = format!(
        "List<{value}> results = [];\n{indent}for (const {item} of {list}) {{\n{indent}    results.add({added});\n{indent}}}\n{indent}"
    );

    let mut edits = imports;
    edits.push(TextEdit::insert(statement as u32, looped));
    edits.push(TextEdit::replace(expression.span(), "results"));

    Some(edits)
}

/// The edit that adds the one `import` line `sentence` names, as `Add `import App.Style;` to the file.`, after the
/// file's last `import` line, or else after its `namespace` line. A sentence that names more or other than one plain
/// line gives none.
fn import_line(context: &Context<'_, '_>, sentence: &str) -> Option<TextEdit> {
    let line = sentence.strip_prefix("Add `")?.strip_suffix("` to the file.")?;
    if !line.starts_with("import ") || line.contains('`') || line.contains(" as ") {
        return None;
    }
    let contents = context.source_file.sharp_source();
    let mut offset = 0;
    let mut after = None;
    for text in contents.split(|byte| *byte == b'\n') {
        let end = offset + text.len();
        let trimmed = text.trim_ascii_start();
        if trimmed.starts_with(b"import ") {
            after = Some((end, format!("\n{line}")));
        } else if trimmed.starts_with(b"namespace ") && after.is_none() {
            after = Some((end, format!("\n\n{line}")));
        }
        offset = end + 1;
    }
    let (at, text) = after?;

    Some(TextEdit::insert(at as u32, text))
}

/// The `T` of `list` when it is a `List<Async<T>>`.
fn listed_async_value(codebase: &CodebaseMetadata, list: &TUnion) -> Option<TUnion> {
    let [TAtomic::Array(TArray::List(list))] = list.types.as_ref() else {
        return None;
    };

    async_value(codebase, &list.element_type)
}

/// The error for `read`, a `List<Async<T>>` where {position} needs a `List<T>`, naming both ways to await its calls.
fn needed_list_await(read: &AsyncListRead, position: &str) -> String {
    let AsyncListRead { list, value, .. } = read;

    format!(
        "`{list}` is a List<Async<{value}>>, and {position} needs the List<{value}>. Await its calls all at once with `await Async.parallel(...{list})`, or one at a time in a loop: `List<{value}> results = []; for (const call of {list}) {{ results.add(await call); }}`."
    )
}

/// A local that holds an `Async<T>` a call made, which an error at the local names if nothing reads it.
pub(crate) struct AsyncStored {
    pub(crate) origin: Span,
    pub(crate) compound: bool,
    pub(crate) variable: String,
    pub(crate) prefix: String,
    pub(crate) call: String,
    pub(crate) value: String,
    pub(crate) at: Span,
}

/// Records the expression `expression` as an `Async<T>` read when its type is one, and as a read of the call that made
/// the local it names.
pub(crate) fn note_async_expression<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    expression: &mago_syntax::cst::Expression<'arena>,
) {
    if !context.dialect.is_sharp() {
        return;
    }
    expect_operands(context, artifacts, expression);
    let Some(read_type) = artifacts.get_expression_type(expression) else {
        return;
    };
    if let mago_syntax::cst::Expression::ArrayAccess(access) = expression.unparenthesized()
        && let Some(read) = context.async_reads.get(&access.array.span()).cloned()
    {
        context.async_reads.insert(expression.span(), AsyncRead { alias: true, element: true, ..read });
    }
    let coalesced = matches!(
        expression.unparenthesized(),
        mago_syntax::cst::Expression::Binary(binary) if binary.operator.is_null_coalesce()
    );
    let value = async_value(context.codebase, read_type).filter(|_| !coalesced);
    let Some(value) = value else {
        let parts = value_parts(expression);
        let element = matches!(
            expression.unparenthesized(),
            mago_syntax::cst::Expression::Array(_) | mago_syntax::cst::Expression::LegacyArray(_)
        );
        // Each operand of a `??` but its last gives the whole its value only when it is not `null`.
        let last = parts.last().copied().filter(|_| coalesced);
        let arms: Vec<AsyncRead> = parts
            .iter()
            .filter_map(|arm| {
                let mut read = context.async_reads.get(arm).cloned()?;
                if coalesced && Some(*arm) != last {
                    read.value_type = read.value_type.to_non_nullable();
                }
                read.element = element;

                Some(read)
            })
            .collect();
        if !arms.is_empty() {
            context.async_arm_reads.insert(expression.span(), arms);
        }
        if let Some(element) = listed_async_value(context.codebase, read_type) {
            let value = display_type(context, &element);
            let awaited_in_turn = awaited_in_turn(context, expression, &element, &value);
            let written = text(context, expression.span());
            let read = AsyncListRead { list: written, value, value_type: element, awaited_in_turn };
            context.async_list_reads.insert(expression.span(), read);
        }

        return;
    };
    let variable = get_direct_variable_id(expression, context.resolved_names);
    let origin = variable.and_then(|variable| block_context.async_origins.get(&variable).copied());
    if let Some(origin) = origin {
        context.async_read_origins.insert(origin);
    }
    let compound =
        origin.map_or_else(|| is_compound(expression), |origin| context.compound_async_origins.contains(&origin));
    let origin = origin.unwrap_or_else(|| expression.span());
    let value_type =
        if context.coalesced_async_origins.contains(&origin) { value.to_non_nullable() } else { value.clone() };
    let read = AsyncRead {
        origin,
        call: text(context, origin),
        compound,
        value: display_type(context, &value),
        value_type,
        element: false,
        within: within(context, block_context),
        from_variable: variable.is_some(),
        alias: false,
    };
    context.async_reads.insert(expression.span(), read);
}

/// Called where the value at `span` is checked against `expected`, the type the code declares there. An `await` is the
/// fix only when the value it gives fits that type, so an error at `span` otherwise keeps its own message, which names
/// both types.
pub(crate) fn expect_value(context: &mut Context<'_, '_>, span: Span, expected: &TUnion) {
    let refused = !expect_where(context, span, |context, value| is_value_of(context, value, expected));
    if refused && async_value(context.codebase, expected).is_none() {
        context.async_refused.insert(span);
    }
}

fn is_value_of(context: &Context<'_, '_>, value: &TUnion, expected: &TUnion) -> bool {
    let mut comparison = ComparisonResult::for_dialect(context.dialect);

    is_contained_by(context.codebase, value, expected, false, false, false, &mut comparison)
}

/// Drops each `await` advice at `span` whose awaited value does not fit what is wanted there, and returns whether every
/// one stays.
fn expect_where(context: &mut Context<'_, '_>, span: Span, fits: impl Fn(&Context<'_, '_>, &TUnion) -> bool) -> bool {
    let fits_read = |read: &AsyncRead| read.element || fits(context, &read.value_type);
    let keeps_its_read = context.async_reads.get(&span).is_none_or(&fits_read);
    let keeps_its_arms = context.async_arm_reads.get(&span).is_none_or(|reads| reads.iter().all(fits_read));
    let keeps_its_list =
        context.async_list_reads.get(&span).is_none_or(|read| fits(context, &get_list(read.value_type.clone())));
    if !keeps_its_read {
        context.async_reads.remove(&span);
    }
    if !keeps_its_arms {
        context.async_arm_reads.remove(&span);
    }
    if !keeps_its_list {
        context.async_list_reads.remove(&span);
    }

    keeps_its_read && keeps_its_arms && keeps_its_list
}

/// Judges the `await` advice of each value `expression` shows or computes with by what it takes: a template a value it
/// shows as text, spec section 8, and an operator a value of its own kind. A condition is judged where it is refused.
fn expect_operands<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    expression: &mago_syntax::cst::Expression<'arena>,
) {
    use mago_syntax::cst::BinaryOperator;
    use mago_syntax::cst::Expression;
    use mago_syntax::cst::StringPart;
    use mago_syntax::cst::UnaryPrefixOperator;

    // What a value awaited, or the value itself, is.
    let awaited = |context: &Context<'_, '_>, operand: &Expression<'arena>| {
        artifacts
            .get_expression_type(operand)
            .map(|held| async_value(context.codebase, held).unwrap_or_else(|| held.clone()))
    };
    match expression {
        Expression::CompositeString(template) => {
            for part in template.parts() {
                let shown = match part {
                    StringPart::Expression(shown) => shown.span(),
                    StringPart::BracedExpression(braced) => braced.expression.span(),
                    StringPart::Literal(_) => continue,
                };
                for span in [shown, part.span()] {
                    expect_where(context, span, |context, value| {
                        crate::expression::composite_string::shows(context.codebase, value)
                    });
                }
            }
        }
        Expression::UnaryPrefix(unary) => {
            let taken = match unary.operator {
                UnaryPrefixOperator::Negation(_)
                | UnaryPrefixOperator::Plus(_)
                | UnaryPrefixOperator::PreIncrement(_)
                | UnaryPrefixOperator::PreDecrement(_) => get_int_or_float(),
                UnaryPrefixOperator::BitwiseNot(_) => get_int(),
                _ => return,
            };
            expect_value(context, unary.operand.span(), &taken);
        }
        Expression::Binary(binary) => {
            let sides = [(binary.lhs, binary.rhs), (binary.rhs, binary.lhs)];
            for (operand, other) in sides {
                let other = awaited(context, other);
                match binary.operator {
                    // A `+` joins a string with a string, and adds a number to a number.
                    BinaryOperator::Addition(_) if other.as_ref().is_some_and(TUnion::is_string) => {
                        expect_value(context, operand.span(), &get_string());
                    }
                    BinaryOperator::Addition(_)
                    | BinaryOperator::Subtraction(_)
                    | BinaryOperator::Multiplication(_)
                    | BinaryOperator::Division(_)
                    | BinaryOperator::Modulo(_)
                    | BinaryOperator::Exponentiation(_) => {
                        expect_value(context, operand.span(), &get_int_or_float());
                    }
                    BinaryOperator::BitwiseAnd(_)
                    | BinaryOperator::BitwiseOr(_)
                    | BinaryOperator::BitwiseXor(_)
                    | BinaryOperator::LeftShift(_)
                    | BinaryOperator::RightShift(_) => expect_value(context, operand.span(), &get_int()),
                    // `==` takes two values of one type, so either may be the narrower one.
                    BinaryOperator::Equal(_) | BinaryOperator::NotEqual(_) => {
                        let Some(other) = other else {
                            continue;
                        };
                        expect_where(context, operand.span(), |context, value| {
                            is_value_of(context, value, &other) || is_value_of(context, &other, value)
                        });
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// The operands of `expression`, an operator that refuses an operand that is an `Async`.
fn operands_refused<'arena>(
    expression: &mago_syntax::cst::Expression<'arena>,
) -> Vec<&'arena mago_syntax::cst::Expression<'arena>> {
    use mago_syntax::cst::Expression;
    use mago_syntax::cst::UnaryPrefixOperator;

    match expression.unparenthesized() {
        Expression::Binary(binary) if !binary.operator.is_null_coalesce() => vec![binary.lhs, binary.rhs],
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::Negation(_) | UnaryPrefixOperator::BitwiseNot(_) => vec![unary.operand],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// Records that the local `variable` holds the `Async<T>` the call `value` made, or that it holds nothing of the kind.
pub(crate) fn note_async_assignment<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    variable: mago_word::Word,
    value: &mago_syntax::cst::Expression<'arena>,
    at: Span,
) {
    if !context.dialect.is_sharp() {
        return;
    }
    let Some(held) = artifacts.get_expression_type(value).and_then(|assigned| async_value(context.codebase, assigned))
    else {
        block_context.async_origins.remove(&variable);

        return;
    };
    if let Some(origin) = get_direct_variable_id(value, context.resolved_names)
        .and_then(|source| block_context.async_origins.get(&source).copied())
    {
        block_context.async_origins.insert(variable, origin);

        return;
    }
    if block_context.locals.get(&variable).and_then(|local| async_value(context.codebase, local)).is_none() {
        block_context.async_origins.remove(&variable);

        return;
    }
    // An operator over an `Async` gives no `Async` to await: it refuses the operand, and the error there says so. A
    // unary `+` refuses nothing, so what it gives stays held.
    if operands_refused(value).iter().any(|operand| {
        artifacts.get_expression_type(operand).and_then(|held| async_value(context.codebase, held)).is_some()
    }) {
        block_context.async_origins.remove(&variable);

        return;
    }
    // The call a `??` falls back from is the `Async`, so its `await` goes on that call and the fallback still runs when
    // the call gives null.
    let value = match value.unparenthesized() {
        mago_syntax::cst::Expression::Binary(binary)
            if binary.operator.is_null_coalesce()
                && artifacts
                    .get_expression_type(binary.lhs)
                    .and_then(|left| async_value(context.codebase, left))
                    .is_some() =>
        {
            // A fallback that gives no `null` leaves the local without one once the call is awaited.
            if artifacts.get_expression_type(binary.rhs).is_some_and(|fallback| !fallback.is_nullable()) {
                context.coalesced_async_origins.insert(binary.lhs.span());
            }

            binary.lhs
        }
        _ => value,
    };
    let origin = value.span();
    block_context.async_origins.insert(variable, origin);
    let compound = is_compound(value);
    if compound {
        context.compound_async_origins.insert(origin);
    }
    let contents = context.source_file.sharp_source();
    let line_start =
        contents[..origin.start.offset as usize].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
    let prefix = String::from_utf8_lossy(&contents[line_start..origin.start.offset as usize]).trim_start().to_owned();
    let stored = AsyncStored {
        origin,
        compound,
        variable: text(context, at),
        prefix,
        call: text(context, origin),
        value: display_type(context, &held),
        at,
    };
    context.async_stored.push(stored);
}

fn within(context: &Context<'_, '_>, block_context: &BlockContext<'_>) -> Within {
    match block_context.scope.get_function_like() {
        Some(function) if function.kind == FunctionLikeKind::Method => Within::Method {
            name: function.original_name.to_string(),
            is_async: function.is_async,
            declaration: async_declaration(context, function),
        },
        _ => Within::Lambda,
    }
}

/// The error for `read` used where its `T` is needed, at the position `position` names, with its fix.
fn needed_await(read: &AsyncRead, position: &str, wrap: bool, fix: bool) -> (String, Vec<TextEdit>) {
    let awaited = || await_edits(read.origin, read.compound, wrap);
    match &read.within {
        Within::Method { name, is_async: false, declaration: Some((_, insert_at)) } => {
            let callee = callee_name(&read.call);
            let message = format!("`{name}` isn't async, so it can't await `{callee}`. Declare `{name}` async.");
            let mut edits = Vec::new();
            if fix {
                edits.push(TextEdit::insert(*insert_at, "async "));
                edits.extend(awaited());
            }

            (message, edits)
        }
        _ => {
            let call = &read.call;
            let value = &read.value;
            let message = needed_value(call, value, position, &awaited_text(call, read.compound));

            (message, if fix { awaited() } else { Vec::new() })
        }
    }
}

/// The message for `call`, an `Async<value>` used at `position`, which needs its `value`, with `written` in its place.
fn needed_value(call: &str, value: &str, position: &str, written: &str) -> String {
    format!("`{call}` gives an Async<{value}>, and {position} needs the {value}. Write `{written}`.")
}

/// Whether `await` written before `expression` would await only a part of it, as the condition of `first ? a : b`, or
/// would not parse, as before a `match`, so the fix awaits it in parentheses.
pub(crate) fn is_compound(expression: &mago_syntax::cst::Expression<'_>) -> bool {
    use mago_syntax::cst::Expression;

    !matches!(
        expression,
        Expression::Parenthesized(_)
            | Expression::Literal(_)
            | Expression::CompositeString(_)
            | Expression::Array(_)
            | Expression::LegacyArray(_)
            | Expression::ArrayAccess(_)
            | Expression::Variable(_)
            | Expression::ConstantAccess(_)
            | Expression::Identifier(_)
            | Expression::Call(_)
            | Expression::Access(_)
            | Expression::Instantiation(_)
            | Expression::MagicConstant(_)
            | Expression::Parent(_)
            | Expression::Static(_)
            | Expression::Self_(_)
    )
}

/// The edits that await the expression at `origin`: `await` before it, around it in parentheses when it is `compound`,
/// and the whole `await` in parentheses too when it is `wrapped`, as the receiver of a member read is.
pub(crate) fn await_edits(origin: Span, compound: bool, wrapped: bool) -> Vec<TextEdit> {
    let (open, close) = match (wrapped, compound) {
        (false, false) => ("await ", ""),
        (false, true) => ("await (", ")"),
        (true, false) => ("(await ", ")"),
        (true, true) => ("(await (", "))"),
    };
    let mut edits = vec![TextEdit::insert(origin.start.offset, open)];
    if !close.is_empty() {
        edits.push(TextEdit::insert(origin.end.offset, close));
    }

    edits
}

/// The text that awaits `call`, in parentheses when it is `compound`.
fn awaited_text(call: &str, compound: bool) -> String {
    if compound { format!("await ({call})") } else { format!("await {call}") }
}

/// The name a call text calls: `refresh` for `this.refresh()` and `get` for `this.http.get(url)`.
fn callee_name(call: &str) -> &str {
    let head = call.split('(').next().unwrap_or(call);

    head.rsplit(['.', ':']).next().unwrap_or(head)
}

const MISMATCH_CODES: [&str; 10] = [
    "invalid-destructuring-source",
    "invalid-array-access",
    "invalid-argument",
    "possibly-invalid-argument",
    "invalid-return-statement",
    "invalid-property-assignment-value",
    "invalid-local-assignment-value",
    "invalid-assignment",
    "invalid-operand",
    "possibly-invalid-operand",
];

fn position_of(code: &str) -> &'static str {
    if code.contains("argument") {
        "this argument"
    } else if code.contains("return") {
        "this `return`"
    } else if code.contains("assignment") {
        "this assignment"
    } else if code.contains("destructuring") {
        "this unpacking"
    } else if code.contains("array-access") {
        "this index"
    } else {
        "this operand"
    }
}

/// `issues`, where each type mismatch at an `Async<T>` is the error that says the `await` is missing, with its fix, and
/// each local that holds an `Async<T>` no code reads is the never-awaited error.
pub(crate) fn explain_async_issues(
    issues: mago_reporting::IssueCollection,
    reads: &mago_hash::HashMap<Span, AsyncRead>,
    arm_reads: &mago_hash::HashMap<Span, Vec<AsyncRead>>,
    list_reads: &mago_hash::HashMap<Span, AsyncListRead>,
    stored: &[AsyncStored],
    read_origins: &mago_hash::HashSet<Span>,
    file: mago_database::file::FileId,
) -> mago_reporting::IssueCollection {
    if reads.is_empty() && arm_reads.is_empty() && list_reads.is_empty() && stored.is_empty() {
        return issues;
    }
    let mut total: mago_hash::HashMap<Span, usize> = mago_hash::HashMap::default();
    for read in reads.values().filter(|read| read.from_variable && !read.alias) {
        *total.entry(read.origin).or_default() += 1;
    }
    let mut explained: mago_hash::HashMap<Span, usize> = mago_hash::HashMap::default();
    for issue in issues.iter() {
        if let Some(span) = issue.primary_span()
            && is_mismatch(issue)
            && let Some(read) = reads.get(&span)
            && read.from_variable
        {
            *explained.entry(read.origin).or_default() += 1;
        }
    }
    let mut converted: mago_hash::HashSet<Span> = mago_hash::HashSet::default();
    let mut edited: mago_hash::HashSet<Span> = mago_hash::HashSet::default();
    let mut result: Vec<Issue> = Vec::new();
    for mut issue in issues {
        let read = issue
            .primary_span()
            .filter(|_| is_mismatch(&issue))
            .and_then(|span| reads.get(&span).map(|read| (span, read)));
        let Some((span, read)) = read else {
            if is_mismatch(&issue)
                && let Some(arms) = issue.primary_span().and_then(|span| arm_reads.get(&span))
                && let Some((first, rest)) = arms.split_first()
            {
                // A part that gives an `Async` where the whole needs its value is awaited in place, each part with
                // its own `await`, and the method made `async` once.
                let (message, mut edits) =
                    needed_await(first, position_of(issue.code.as_deref().unwrap_or_default()), false, true);
                for arm in rest {
                    edits.extend(await_edits(arm.origin, arm.compound, false));
                }
                issue.message = message;
                issue.code = Some(IssueCode::AsyncNeedsAwait.to_string());
                issue.notes.clear();
                issue.help = None;
                result.push(issue.with_file_edits(file, edits));
                continue;
            }
            if is_mismatch(&issue)
                && let Some(listed) = issue.primary_span().and_then(|span| list_reads.get(&span))
            {
                issue.message = needed_list_await(listed, position_of(issue.code.as_deref().unwrap_or_default()));
                issue.notes.clear();
                issue.help = None;
                if let Some(edits) = listed.awaited_in_turn.clone() {
                    issue.code = Some(IssueCode::AsyncNeedsAwait.to_string());
                    result.push(issue.with_file_edits(file, edits));
                    continue;
                }
            }
            result.push(issue);
            continue;
        };
        if !converted.insert(span) {
            continue;
        }
        let position = position_of(issue.code.as_deref().unwrap_or_default());
        let fixable = !read.from_variable || total.get(&read.origin) == explained.get(&read.origin);
        let fix = fixable && edited.insert(read.origin);
        let indexed = issue.code.as_deref() == Some("invalid-array-access");
        let (message, edits) = needed_await(read, position, indexed, fix);
        issue.message = message;
        issue.code = Some(IssueCode::AsyncNeedsAwait.to_string());
        issue.notes.clear();
        issue.help = None;
        if !edits.is_empty() {
            issue = issue.with_file_edits(file, edits);
        }
        result.push(issue);
    }
    for held in stored.iter().filter(|held| !read_origins.contains(&held.origin)) {
        let message = format!(
            "`{}` holds an Async<{}> that is never awaited, so it never runs. Write `{}{}`.",
            held.variable,
            held.value,
            held.prefix,
            awaited_text(&held.call, held.compound)
        );
        let issue = Issue::error(message)
            .with_code(IssueCode::AsyncNotAwaited.to_string())
            .with_annotation(Annotation::primary(held.at).with_message("This `Async` never runs."))
            .with_file_edits(file, await_edits(held.origin, held.compound, false));
        result.push(issue);
    }

    result.into_iter().collect()
}

fn is_mismatch(issue: &Issue) -> bool {
    issue.level == mago_reporting::Level::Error
        && issue.code.as_deref().is_some_and(|code| MISMATCH_CODES.contains(&code))
}

/// The never-awaited error for the statement `expression`, an `Async<T>` its statement drops.
pub(crate) fn report_dropped<'arena>(
    context: &mut Context<'_, 'arena>,
    block_context: &BlockContext<'_>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    expression: &mago_syntax::cst::Expression<'arena>,
) {
    // Plain PHP has no `await`: its call of an `async` member runs it to its end, spec section 34.
    if !context.dialect.is_sharp() {
        return;
    }
    let dropped = |expression: &mago_syntax::cst::Expression<'arena>| {
        artifacts.get_expression_type(expression).and_then(|value| dropped_async_value(context.codebase, value))
    };
    let expression = expression.unparenthesized();
    let Some(value) = dropped(expression) else {
        return;
    };
    match expression {
        // An assignment that refused its right side already says why, and no `await` fixes it.
        mago_syntax::cst::Expression::Assignment(assignment)
            if context.async_refused.contains(&assignment.rhs.span()) =>
        {
            return;
        }
        // An assignment stores its right side, so the `await` goes there and the target holds the call's result.
        mago_syntax::cst::Expression::Assignment(assignment) if dropped(assignment.rhs).is_some() => {
            return report_dropped(context, block_context, artifacts, assignment.rhs);
        }
        // A `??` falls back from its left side, so the `await` goes on that call and the fallback still runs.
        mago_syntax::cst::Expression::Binary(binary)
            if binary.operator.is_null_coalesce() && dropped(binary.lhs).is_some() =>
        {
            return report_dropped(context, block_context, artifacts, binary.lhs);
        }
        // Each `match` arm gives its own value, so each arm that drops an `Async` awaits its own call.
        mago_syntax::cst::Expression::Match(r#match) => {
            for arm in r#match.arms.iter() {
                report_dropped(context, block_context, artifacts, arm.expression());
            }

            return;
        }
        _ => {}
    }
    // `await` takes only an `Async`, so a value that may be `null` or another value instead gets no `await`: a nullsafe
    // call is awaited after a check of its receiver for null.
    let partial = artifacts
        .get_expression_type(expression)
        .is_some_and(|dropped| async_value(context.codebase, dropped).is_none());
    if partial {
        let call = text(context, expression.span());
        let message = match expression {
            mago_syntax::cst::Expression::Call(mago_syntax::cst::Call::NullSafeMethod(nullsafe)) => {
                let receiver = text(context, nullsafe.object.span());
                let rest = text(context, Span::between(nullsafe.method.span(), expression.span()));
                format!(
                    "`{call}` gives an Async that nothing awaits, and it never runs. Check `{receiver}` for null, then await the call: `if ({receiver} != null) {{ await {receiver}.{rest}; }}`."
                )
            }
            _ => format!("`{call}` gives an Async that nothing awaits, and it never runs. Await the Async it gives."),
        };
        context.collector.report_with_code(
            IssueCode::AsyncNotAwaited,
            Issue::error(message)
                .with_annotation(Annotation::primary(expression.span()).with_message("This `Async` never runs.")),
        );

        return;
    }
    // A local holds the `Async` its call made, so the `await` goes on that call, once, and not on each read of the local,
    // which a loop would run again.
    let origin = get_direct_variable_id(expression, context.resolved_names)
        .and_then(|variable| block_context.async_origins.get(&variable).copied());
    let span = origin.unwrap_or_else(|| expression.span());
    let call = text(context, span);
    let value = display_type(context, &value);
    let compound =
        origin.map_or_else(|| is_compound(expression), |origin| context.compound_async_origins.contains(&origin));
    let awaited = awaited_text(&call, compound);
    let issue = Issue::error(format!(
        "`{call}` is an Async<{value}> that is never awaited, so it never runs. Write `{awaited}`."
    ))
    .with_annotation(Annotation::primary(expression.span()).with_message("This `Async` never runs."));

    context.collector.propose_with_code(IssueCode::AsyncNotAwaited, issue, |edits| {
        edits.extend(await_edits(span, compound, false));
    });
}

/// Spec section 34: refuses `value`, the value an `async` lambda gives, where it is an `Async<T>` and the body's own result
/// `declared` is no `Async`: an `Async` nothing awaits, as `async () => this.inner()` gives. The fix drops the `async` of
/// a lambda whose whole body is a call with no `await` in it, which then gives that `Async` itself, and awaits the value
/// otherwise.
pub(crate) fn report_given_async<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &crate::artifacts::AnalysisArtifacts,
    value: &mago_syntax::cst::Expression<'arena>,
    declared: Option<&TUnion>,
) {
    use mago_syntax::cst::Expression;

    if !context.dialect.is_sharp() {
        return;
    }
    let Some(body) = block_context
        .scope
        .get_function_like()
        .filter(|body| body.is_async && (body.kind.is_closure() || body.kind.is_arrow_function()))
    else {
        return;
    };
    if declared.is_some_and(|declared| async_value(context.codebase, declared).is_some()) {
        return;
    }
    let Some(given_type) = artifacts.get_expression_type(value) else {
        return;
    };
    let Some(given) = async_value(context.codebase, given_type) else {
        if nullable_async_value(context.codebase, given_type).is_some()
            && let Some(check) = null_check(context, artifacts, value)
        {
            let call = text(context, value.span());
            let shown = display_type(context, given_type);
            let issue = Issue::error(format!(
                "`{call}` gives an {shown} that nothing awaits, so the call never runs. Run it behind a null check: {check}."
            ))
            .with_annotation(Annotation::primary(value.span()).with_message("This `Async` is never awaited."));
            context.collector.report_with_code(IssueCode::AsyncNeedsAwait, issue);
        }

        return;
    };
    let call = text(context, value.span());
    let compound = is_compound(value);
    // A call that awaits in its arguments keeps the lambda `async`, which its `await` needs, so the fix awaits the call.
    let awaits = has_await(value);
    let lambda_async =
        (body.kind.is_arrow_function() && !awaits && matches!(value.unparenthesized(), Expression::Call(_)))
            .then(|| text(context, body.span))
            .and_then(|lambda| lambda.strip_prefix("async").map(|rest| lambda.len() - rest.trim_start().len()))
            .map(|length| Span::new(body.span.file_id, body.span.start, body.span.start.forward(length as u32)));
    let value_shown = display_type(context, &given);
    let message = match lambda_async {
        Some(keyword) => {
            let lambda = text(context, body.span);
            let written = lambda[(keyword.end.offset - keyword.start.offset) as usize..].to_owned();
            needed_value(&call, &value_shown, "this lambda's result", &written)
        }
        None if body.kind.is_arrow_function() => {
            needed_value(&call, &value_shown, "this lambda's result", &awaited_text(&call, compound))
        }
        None => needed_value(&call, &value_shown, "this `return`", &awaited_text(&call, compound)),
    };
    let issue = Issue::error(message)
        .with_annotation(Annotation::primary(value.span()).with_message("This `Async` needs an `await`."));

    context.collector.propose_with_code(IssueCode::AsyncNeedsAwait, issue, |edits| match lambda_async {
        Some(keyword) => edits.push(TextEdit::delete(keyword)),
        None => edits.extend(await_edits(value.span(), compound, false)),
    });
}

/// Whether `expression` holds an `await` anywhere in it.
pub(crate) fn has_await(expression: &mago_syntax::cst::Expression<'_>) -> bool {
    use mago_syntax::cst::Expression;
    use mago_syntax::cst::Node;
    use mago_syntax::cst::UnaryPrefixOperator;

    !Node::Expression(expression)
        .filter_map(|node| {
            matches!(
                node,
                Node::Expression(Expression::UnaryPrefix(UnaryPrefix { operator: UnaryPrefixOperator::Await(_), .. }))
            )
            .then_some(())
        })
        .is_empty()
}

/// The value of each `Async` a dropped value of type `dropped` may hold, as a nullsafe call or a `??` gives one beside
/// `null` or a fallback, and `None` when it holds no `Async`.
pub(crate) fn dropped_async_value(codebase: &CodebaseMetadata, dropped: &TUnion) -> Option<TUnion> {
    let asyncs: Vec<TAtomic> = dropped
        .types
        .iter()
        .filter(|atomic| {
            matches!(atomic, TAtomic::Object(TObject::Named(named)) if named.get_name().as_bytes().eq_ignore_ascii_case(ASYNC.as_bytes()))
        })
        .cloned()
        .collect();
    if asyncs.is_empty() {
        return None;
    }

    async_value(codebase, &TUnion::from_vec(asyncs))
}

/// The error for the receiver `object`, an `Async<T>` that `selector` reads a member of, and the receiver typed as its
/// `T` so the member's own checks go on.
pub(crate) fn check_receiver<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &mut crate::artifacts::AnalysisArtifacts,
    object: &mago_syntax::cst::Expression<'arena>,
    selector: Span,
) {
    let Some(value) =
        artifacts.get_expression_type(object).and_then(|received| async_value(context.codebase, received))
    else {
        return;
    };
    let origin = get_direct_variable_id(object, context.resolved_names)
        .and_then(|variable| block_context.async_origins.get(&variable).copied());
    if let Some(origin) = origin {
        context.async_read_origins.insert(origin);
    }
    let compound =
        origin.map_or_else(|| is_compound(object), |origin| context.compound_async_origins.contains(&origin));
    let read = AsyncRead {
        origin: origin.unwrap_or_else(|| object.span()),
        call: text(context, origin.unwrap_or_else(|| object.span())),
        compound,
        value: display_type(context, &value),
        value_type: value.clone(),
        element: false,
        within: within(context, block_context),
        from_variable: origin.is_some(),
        alias: false,
    };
    let member = format!("`.{}`", text(context, selector));
    // The receiver a receiver of this one starts with is awaited by that one's fix first, since both would open their
    // `(await` at one offset, and the analysis after it fixes this one.
    let nested = origin.is_none() && !context.awaited_receiver_starts.insert(object.span().start.offset);
    let (message, edits) = needed_await(&read, &member, origin.is_none(), !nested);
    let issue = Issue::error(message)
        .with_annotation(Annotation::primary(object.span()).with_message("This `Async` needs an `await`."));

    context.collector.propose_with_code(IssueCode::AsyncNeedsAwait, issue, |proposed| proposed.extend(edits));
    artifacts.set_expression_type(object, value);
}
