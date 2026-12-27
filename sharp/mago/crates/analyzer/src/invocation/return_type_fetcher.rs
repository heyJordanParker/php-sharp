use std::collections::BTreeMap;
use std::sync::Arc;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::ttype::add_union_type;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::array::keyed::TKeyedArray;
use mago_codex::ttype::atomic::array::list::TList;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::combiner::CombinerOptions;
use mago_codex::ttype::get_array_parameters;
use mago_codex::ttype::get_list;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::get_object_collection;
use mago_codex::ttype::get_php_received_type;
use mago_codex::ttype::get_sharp_received_type;
use mago_codex::ttype::is_key_type;
use mago_codex::ttype::template::TemplateResult;
use mago_codex::ttype::union::TUnion;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_word::Word;
use mago_word::WordMap;

use crate::artifacts::AnalysisArtifacts;
use crate::async_call::async_of;
use crate::async_call::async_value;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::invocation::Invocation;
use crate::invocation::InvocationArgumentsSource;
use crate::invocation::InvocationTarget;
use crate::invocation::resolver::resolve_invocation_type;
use crate::invocation::route_handlers;
use crate::resolver::extension::is_collection_member;
use crate::statement::class_like::r#struct::report_class_held_by_key;
use crate::statement::function_like::collection_key_error;
use crate::statement::function_like::known_type_or_error;
use crate::utils::names::display_sharp_type;
use crate::utils::names::is_prelude_stub;

pub fn fetch_invocation_return_type<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    invocation: &Invocation<'ctx, '_, 'arena>,
    template_result: &TemplateResult,
    parameters: &WordMap<TUnion>,
) -> Result<TUnion, AnalysisError> {
    record_resolved_return_type(context, artifacts, invocation, template_result, parameters);
    if context.dialect.is_sharp() {
        hold_mcp_tools(context, block_context, artifacts, invocation);
        if is_method(&invocation.target, b"Sharp\\Net\\Tenants", b"run")
            && let Some(tenant) = artifacts
                .inferred_type_arguments
                .get(&(invocation.span.start.offset, invocation.span.end.offset))
                .and_then(|type_arguments| type_arguments.first())
        {
            crate::statement::module::check_tenants_run(context, &tenant.clone(), invocation.span);
        }
        route_handlers::check_route_handlers(context, block_context, invocation);
        route_handlers::check_route_defaults(context, artifacts, invocation);
    }
    if context.dialect.is_sharp()
        && let Some(return_type) = fetch_list_wrap_return_type(context, artifacts, invocation)
    {
        return Ok(return_type);
    }

    if context.dialect.is_sharp()
        && let Some(return_type) = fetch_parallel_return_type(context, artifacts, invocation)
    {
        return Ok(return_type);
    }

    let made = made_collection(&invocation.target).filter(|_| context.dialect.is_sharp());
    if matches!(made, Some(TArray::List(_))) {
        return Ok(fetch_set_return_type(context, invocation, template_result, parameters));
    }

    // `groupBy` and `associateBy` key the `Map` they return by the key their function returns. An extension member's call
    // passes its receiver first, and its last type argument is the key's.
    let selector_index =
        usize::from(matches!(invocation.arguments_source, InvocationArgumentsSource::ExtensionReceiver(..)));
    if context.dialect.is_sharp()
        && let Some(argument) =
            invocation.arguments_source.get_argument(selector_index).filter(|argument| !argument.is_unpacked())
        && let Some(selector) = argument.value()
        && let Some(key_type) = artifacts
            .inferred_type_arguments
            .get(&(invocation.span.start.offset, invocation.span.end.offset))
            .and_then(|type_arguments| type_arguments.last())
    {
        // A key is checked only where a function fills the key parameter. Otherwise the argument check refused the
        // call, and the key it left is no key the code wrote.
        let fills_key_parameter = argument.get_parameter_name().is_none_or(|name| name == b"key")
            && artifacts.get_expression_type(selector).is_some_and(TUnion::is_callable);

        if keys_a_map_by_its_function(&invocation.target) && fills_key_parameter {
            // A key that keys no `Map`, or a struct that holds a class instance, spec section 10, is refused.
            let is_refused = if is_key_type(key_type, context.codebase) {
                report_class_held_by_key(context, key_type, false, selector.span())
            } else {
                let key_name = display_sharp_type(context, key_type);
                let error = collection_key_error(context.codebase, key_type, key_name.as_str(), false, selector.span());
                context.collector.report_with_code(IssueCode::TemplateConstraintViolation, error);

                true
            };
            if is_refused {
                // The refused key is an error, so the code that reads the `Map` adds no second issue.
                let declared = fetch_declared_invocation_return_type(context, invocation, template_result, parameters);
                let value_type = declared
                    .get_single_array()
                    .map_or_else(get_mixed, |array| get_array_parameters(array, context.codebase).1);
                let map = TKeyedArray::new_with_parameters(
                    Arc::new(TUnion::from_atomic(TAtomic::Error)),
                    Arc::new(value_type),
                );

                return Ok(TUnion::from_atomic(TAtomic::Array(TArray::Keyed(map))));
            }
        }
    }

    if let Some(return_type) = fetch_invocation_provider_return_type(context, block_context, artifacts, invocation) {
        return Ok(return_type);
    }

    if made.is_some() {
        return Ok(fetch_map_return_type(context, invocation, template_result, parameters));
    }

    let return_type = fetch_declared_invocation_return_type(context, invocation, template_result, parameters);
    // Spec section 12: a `Sharp\Map` or `Sharp\Set` object plain PHP returns is the `Map` or `Set` PHP# code types, so
    // `Map.from(array)` gives the `Map<int|string, Any?>` a `Map` of that type is.
    if context.dialect.is_sharp() && return_type.types.iter().any(|atomic| matches!(atomic, TAtomic::Object(_))) {
        let types = return_type
            .types
            .iter()
            .map(|atomic| match atomic {
                TAtomic::Object(object) => get_object_collection(object.clone()),
                atomic => atomic.clone(),
            })
            .collect();

        return Ok(return_type.clone_with_types(types));
    }

    Ok(return_type)
}

/// Records the type the PHP# call `invocation` of plain PHP resolves a conditional declared result to, as plain PHP
/// gives it, so the bridge reads the value with the keys of that branch, spec section 12: `array_slice`'s
/// `array<int, V>` for `$preserve_keys` `true` holds a list whose keys may have gaps, and its `list<V>` holds none.
fn record_resolved_return_type(
    context: &Context<'_, '_>,
    artifacts: &mut AnalysisArtifacts,
    invocation: &Invocation<'_, '_, '_>,
    template_result: &TemplateResult,
    parameters: &WordMap<TUnion>,
) {
    let Some(declared) = invocation.target.get_return_type() else {
        return;
    };
    if !gives_plain_result(context, invocation)
        || !declared.types.iter().any(|atomic| matches!(atomic, TAtomic::Conditional(_)))
    {
        return;
    }
    let resolved = resolve_invocation_type(context, invocation, template_result, parameters, declared.clone());

    artifacts.record_resolved_return_type(invocation.span, resolved, context.codebase);
}

/// Whether the PHP# call `invocation` runs plain PHP, whose result PHP# reads as `get_sharp_received_type` says. A
/// method of the prelude's stubs of PHP#'s own classes gives what PHP# declares.
fn gives_plain_result(context: &Context<'_, '_>, invocation: &Invocation<'_, '_, '_>) -> bool {
    context.dialect.is_sharp()
        && invocation.target.get_function_like_metadata().is_some_and(|metadata| !metadata.flags.is_sharp())
        && !matches!(
            invocation.target.get_function_like_identifier(),
            Some(FunctionLikeIdentifier::Method(class, _)) if is_prelude_stub(*class)
        )
}

/// Gives PHP#'s `Async.parallel` its result type, spec section 34: calls written one by one give a tuple of their
/// results, each typed as its own call, and one spread list of calls gives the list of its results. Calls written one by
/// one beside a spread are refused. A refused call keeps the list its declaration gives, so the code around it adds no
/// second issue.
fn fetch_parallel_return_type(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    invocation: &Invocation<'_, '_, '_>,
) -> Option<TUnion> {
    if !is_method(&invocation.target, b"Sharp\\Async", b"parallel") {
        return None;
    }

    let arguments = invocation.arguments_source.get_arguments();
    let spreads = arguments.iter().filter(|argument| argument.is_unpacked()).count();
    if spreads > 1 || (spreads == 1 && arguments.len() > 1) {
        context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error(
                "`Async.parallel` takes calls written one by one, or one spread list, not both. Write the list's calls into the same list, or await them in a second `Async.parallel`.",
            )
            .with_annotation(Annotation::primary(invocation.arguments_source.span()).with_message("These calls are written both ways.")),
        );

        return None;
    }
    if spreads == 1 {
        let spread = arguments.first()?.value()?;
        let calls = artifacts.get_expression_type(spread)?.get_single_array()?;
        let result = async_value(context.codebase, &get_array_parameters(calls, context.codebase).1)?;

        return Some(async_of(get_list(result)));
    }

    let mut results = BTreeMap::new();
    for (position, argument) in arguments.iter().enumerate() {
        let call = artifacts.get_expression_type(argument.value()?)?;
        results.insert(position, (false, async_value(context.codebase, call)?));
    }

    Some(async_of(TUnion::from_atomic(TAtomic::Array(TArray::List(TList::from_known_elements(results))))))
}

/// Spec section 29: an MCP server serves each route's handler marked `[McpTool]` and each `.tool(method)`, so a method
/// a `Routes` call takes is held by it, which the project's use findings read of each tool. A `.tool` of anything but a
/// method marked `[McpTool]` serves nothing, and is refused.
fn hold_mcp_tools(
    context: &mut Context<'_, '_>,
    block_context: &BlockContext<'_>,
    artifacts: &mut AnalysisArtifacts,
    invocation: &Invocation<'_, '_, '_>,
) {
    let Some(FunctionLikeIdentifier::Method(class, method)) = invocation.target.get_function_like_identifier() else {
        return;
    };
    if !class.as_bytes().eq_ignore_ascii_case(b"Sharp\\Net\\Routes") {
        return;
    }
    let method = method.as_bytes().to_ascii_lowercase();
    let handler_at = match method.as_slice() {
        b"get" | b"post" | b"put" | b"patch" | b"delete" => 1,
        b"map" => 2,
        b"tool" => 0,
        _ => return,
    };
    let Some(handler) = invocation.arguments_source.get_argument(handler_at).and_then(|argument| argument.value())
    else {
        return;
    };
    let codebase = context.codebase;
    let tools: Vec<(Word, Word)> = artifacts
        .get_expression_type(handler)
        .into_iter()
        .flat_map(|given| given.types.iter())
        .filter_map(|atomic| {
            let TAtomic::Callable(TCallable::Signature(signature)) = atomic else {
                return None;
            };
            let Some(FunctionLikeIdentifier::Method(class, method)) = signature.get_source() else {
                return None;
            };
            let id = codebase.get_declaring_method_identifier(&MethodIdentifier::new(class, method));
            let declared = codebase.get_method(id.get_class_name(), id.get_method_name())?;
            declared
                .attributes
                .iter()
                .any(|attribute| attribute.name.as_bytes() == b"Sharp\\Net\\McpTool")
                .then(|| (codebase.class_key(id.get_class_name()), codebase.held_tool_key(id.get_method_name())))
        })
        .collect();
    if tools.is_empty() && method == b"tool" {
        context.collector.report_with_code(
            IssueCode::InvalidArgument,
            Issue::error("`.tool` takes a method marked `[McpTool]`, which names the tool an agent calls.")
                .with_annotation(Annotation::primary(handler.span()).with_message("Passed here.")),
        );
    }
    for tool in tools {
        artifacts.symbol_references.add_reference_to_class_member(&block_context.scope, tool, false);
    }
}

/// Gives PHP#'s `List.wrap(value)` its type `List<T>`, and refuses it when `T` could itself be a list, as spec section
/// 24 decides. `wrap` returns a `List` as it is, so it cannot tell a value that is a list from a list of values. A `Map`
/// or a `Set` is one object, which `wrap` holds in a one-element `List` as any other value. `T` is the value's parts that
/// are not lists plus the elements of its lists, or the value's whole type when every part of it is a list. A refused
/// call keeps `List<T>`, so the code around it adds no second issue.
fn fetch_list_wrap_return_type(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    invocation: &Invocation<'_, '_, '_>,
) -> Option<TUnion> {
    if !is_method(&invocation.target, b"Sharp\\List", b"wrap") {
        return None;
    }

    let value = invocation.arguments_source.get_argument(0).filter(|argument| !argument.is_unpacked())?.value()?;
    let value_type = artifacts.get_expression_type(value)?;
    let codebase = context.codebase;

    let is_list = |atomic: &TAtomic| matches!(atomic, TAtomic::Array(TArray::List(_)));
    let element_type = if value_type.types.iter().all(is_list) {
        value_type.clone()
    } else {
        value_type.types.iter().fold(None, |element_type: Option<TUnion>, atomic| {
            let part = match atomic {
                TAtomic::Array(list @ TArray::List(_)) => get_array_parameters(list, codebase).1,
                _ => TUnion::from_atomic(atomic.clone()),
            };

            Some(match element_type {
                Some(element_type) => add_union_type(element_type, &part, codebase, CombinerOptions::default()),
                None => part,
            })
        })?
    };

    let source = String::from_utf8_lossy(
        context
            .source_file
            .sharp_source()
            .get(value.start_offset() as usize..value.end_offset() as usize)
            .unwrap_or_default(),
    );
    let value_text = display_sharp_type(context, value_type);
    let message = if value_type.has_mixed() {
        format!("T is {value_text}, which could itself be a list; check what `{source}` is with `is` first")
    } else {
        let lists: Vec<TAtomic> = element_type.types.iter().filter(|atomic| is_list(atomic)).cloned().collect();
        if lists.is_empty() {
            return Some(get_list(element_type));
        }

        let reason = if lists.len() == element_type.types.len() { "itself a" } else { "which can be a" };
        let list_type = display_sharp_type(context, &TUnion::from_vec(lists));

        format!(
            "T is {}, {reason} list; write `{source} is {list_type} one ? [one] : {source}`",
            display_sharp_type(context, &element_type)
        )
    };

    context.collector.report_with_code(
        IssueCode::InvalidArgument,
        Issue::error(message)
            .with_annotation(Annotation::primary(value.span()).with_message(format!("This is `{value_text}`.")))
            .with_note("`wrap` returns a `List` as it is."),
    );

    Some(get_list(element_type))
}

/// Gives an engine function that makes a `Set`, as [`made_collection`] says, as the `Sharp\Internal\toSet` a `List<T>`'s
/// `toSet` calls and the `Sharp\Internal\filterElements` a `Set<T>`'s `filter` calls, the type `Set<T>`. A docblock
/// writes no `Set`, so they declare a list of the elements, and the call holds them as a `Set`.
fn fetch_set_return_type(
    context: &Context<'_, '_>,
    invocation: &Invocation<'_, '_, '_>,
    template_result: &TemplateResult,
    parameters: &WordMap<TUnion>,
) -> TUnion {
    let declared = fetch_declared_invocation_return_type(context, invocation, template_result, parameters);
    let element_type =
        declared.get_single_array().map_or_else(get_mixed, |array| get_array_parameters(array, context.codebase).1);

    TUnion::from_atomic(TAtomic::Array(TArray::Set(Arc::new(element_type))))
}

/// Gives an engine function that makes a `Map`, as [`made_collection`] says, the `Map` of the keys and values its
/// declared array has, as `Map<int, T>` for the `Sharp\Internal\entries` a `List<T>`'s `entries` calls. A plain PHP
/// function's `array<int, T>` reads as a `List`, so the call holds the values under their keys as a `Map`.
fn fetch_map_return_type(
    context: &Context<'_, '_>,
    invocation: &Invocation<'_, '_, '_>,
    template_result: &TemplateResult,
    parameters: &WordMap<TUnion>,
) -> TUnion {
    let declared = fetch_declared_invocation_return_type(context, invocation, template_result, parameters);
    let (key_type, value_type) = declared
        .get_single_array()
        .map_or_else(|| (get_mixed(), get_mixed()), |array| get_array_parameters(array, context.codebase));
    let map = TKeyedArray::new_with_parameters(Arc::new(key_type), Arc::new(value_type));

    TUnion::from_atomic(TAtomic::Array(TArray::Keyed(map)))
}

/// The array an engine function declares it returns when it makes a `Map` or a `Set`, which a parameter it marks
/// `#[TakesResultType]` says, as the bridge passes that parameter the type arguments of what the call gives, or its
/// declared return of `\Sharp\Set`, a `Set` of the type of the one it reads, which no docblock can write: a list for a
/// `Set` of its elements, and any other array for a `Map` of its keys and values. None for any other function.
fn made_collection<'target>(target: &InvocationTarget<'target>) -> Option<&'target TArray> {
    let metadata = target.get_function_like_metadata()?;
    let marked = metadata.parameters.iter().any(|parameter| {
        parameter.attributes.iter().any(|attribute| attribute.name.as_bytes().eq_ignore_ascii_case(TAKES_RESULT_TYPE))
    });
    let makes_set = metadata.return_type_declaration_metadata.as_ref().is_some_and(|declared| {
        declared.type_union.types.iter().any(|atomic| {
            matches!(atomic, TAtomic::Object(TObject::Named(named)) if named.name.as_bytes().eq_ignore_ascii_case(b"Sharp\\Set"))
        })
    });

    (marked || makes_set).then(|| metadata.return_type_metadata.as_ref()?.type_union.get_single_array()).flatten()
}

/// The prelude attribute that marks the parameter of an engine function that makes a `Map` or a `Set`.
const TAKES_RESULT_TYPE: &[u8] = b"Sharp\\Internal\\TakesResultType";

/// Whether `target` keys the `Map` it returns by what its function returns: a PHP# collection's member, or an engine
/// function that makes a `Map`, as [`made_collection`] says, whose `Map` is keyed by a type parameter the collection it
/// takes first doesn't hold, as a `List`'s `groupBy<TKey>` and the `Sharp\Internal\groupBy` it runs are. A `.sharp`
/// call checks that key by spec sections 10 and 12's rule, where a backed enum or a struct keys a `Map` too, so it
/// infers their `G` without the `array-key` bound a `.php` call checks it by.
pub(crate) fn keys_a_map_by_its_function(target: &InvocationTarget<'_>) -> bool {
    let Some(metadata) = target.get_function_like_metadata() else {
        return false;
    };
    let is_member = matches!(target.get_function_like_identifier(),
        Some(FunctionLikeIdentifier::Method(class, _)) if is_collection_member(*class, metadata));
    let returned = metadata.return_type_metadata.as_ref().and_then(|returned| returned.type_union.get_single_array());
    let Some(TArray::Keyed(TKeyedArray { parameters: Some((key, _)), .. })) = returned else {
        return false;
    };
    let taken = metadata
        .parameters
        .first()
        .and_then(|collection| collection.get_type_metadata())
        .map(|collection| collection.type_union.get_template_types())
        .unwrap_or_default();

    (is_member || made_collection(target).is_some())
        && key.types.iter().all(|atomic| matches!(atomic, TAtomic::GenericParameter(_)) && !taken.contains(&atomic))
}

/// Whether `target` is the method `method` of the class `class`.
pub(super) fn is_method(target: &InvocationTarget<'_>, class: &[u8], method: &[u8]) -> bool {
    matches!(
        target.get_function_like_identifier(),
        Some(FunctionLikeIdentifier::Method(called_class, called_method))
            if called_class.as_bytes().eq_ignore_ascii_case(class) && called_method.as_bytes().eq_ignore_ascii_case(method)
    )
}

/// Requests a custom return type from registered providers and reports provider issues.
///
pub(crate) fn fetch_invocation_provider_return_type<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &AnalysisArtifacts,
    invocation: &Invocation<'ctx, '_, 'arena>,
) -> Option<TUnion> {
    let identifier = invocation.target.get_function_like_identifier()?;

    fetch_function_like_provider_return_type(context, block_context, artifacts, identifier, invocation)
}

/// Requests a custom return type for an explicit function-like identifier.
///
/// This permits dynamic method calls to match the method requested by the user
/// while retaining `__call` or `__callStatic` as the invocation's native target.
///
pub(crate) fn fetch_function_like_provider_return_type<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &AnalysisArtifacts,
    identifier: &FunctionLikeIdentifier,
    invocation: &Invocation<'ctx, '_, 'arena>,
) -> Option<TUnion> {
    if let Some(result) = context.plugin_registry.get_function_like_return_type(
        context.codebase,
        context.source_file,
        block_context,
        artifacts,
        identifier,
        invocation,
        context.external_analysis_session,
    ) {
        for reported_issue in result.issues {
            context.collector.report_with_code(reported_issue.code, reported_issue.issue);
        }

        if let Some(ty) = result.return_type {
            return Some(ty);
        }
    }

    None
}

/// Resolves the declared return type of an invocation without consulting providers.
pub(crate) fn fetch_declared_invocation_return_type(
    context: &Context<'_, '_>,
    invocation: &Invocation<'_, '_, '_>,
    template_result: &TemplateResult,
    parameters: &WordMap<TUnion>,
) -> TUnion {
    let mut resulting_type = if let Some(return_type) = invocation.target.get_return_type().cloned() {
        resolve_invocation_type(context, invocation, template_result, parameters, return_type)
    } else {
        get_mixed()
    };

    // What plain PHP returns arrives in PHP# as PHP# reads it, and what PHP# returns reaches plain PHP as plain PHP reads
    // it. A function value with no declaration, as a PHP# lambda, returns the PHP# type its function type writes.
    let function_like_metadata = invocation.target.get_function_like_metadata();
    match function_like_metadata {
        Some(metadata) if metadata.flags.is_sharp() => {
            resulting_type = known_type_or_error(resulting_type);
            if !context.dialect.is_sharp() {
                resulting_type = get_php_received_type(&resulting_type, context.codebase);
            }
        }
        _ if gives_plain_result(context, invocation) => {
            resulting_type = get_sharp_received_type(&resulting_type);
        }
        _ => {}
    }

    if function_like_metadata.is_some_and(|metadata| metadata.flags.is_by_reference()) {
        resulting_type.set_by_reference(true);
    }

    // Plain PHP's call of an `async` member runs it to its end and gives its value, spec section 34.
    if function_like_metadata.is_some_and(|metadata| metadata.is_async) && context.dialect.is_sharp() {
        return async_of(resulting_type);
    }

    resulting_type
}
