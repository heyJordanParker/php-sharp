use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::callable::TCallableSignature;
use mago_codex::ttype::cast::cast_atomic_to_callable;
use mago_codex::ttype::expander::contains_parameter_variable;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::template::TemplateResult;
use mago_codex::ttype::union::TUnion;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionCall;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::NullSafeFunctionCall;
use mago_word::Word;
use mago_word::ascii_lowercase_word;
use mago_word::word;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::artifacts::CallTarget;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::expression::access::analyze_through_value;
use crate::expression::call::analyze_invocation_targets;
use crate::expression::call::get_function_like_target;
use crate::expression::call::get_function_like_target_with_skip;
use crate::expression::call::report_missing_function;
use crate::expression::is_refused_type;
use crate::expression::variable::read_variable;
use crate::invocation::InvocationArgumentsSource;
use crate::invocation::InvocationTarget;
use crate::plugin::ExpressionHookResult;
use crate::plugin::context::HookContext;
use crate::plugin::hook::NamedCall;
use crate::resolver::class_name::report_keyword_in_another_case;
use crate::resolver::property::check_redundant_nullsafe;
use crate::statement::class_like::law::uncallable_law;
use crate::utils::expression::get_bare_name_variable_id;
use crate::utils::names::display_atomic;
use crate::utils::names::display_code_member;
use crate::utils::names::display_function_like_identifier;
use crate::utils::quoted_source;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for FunctionCall<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        // PHP# calls no function by its bare name, so a bare call whose name spells a keyword in another case, as
        // `Typeof(Order)`, is the keyword, spec section 2. Its arguments are the keyword's, so nothing else is checked.
        if let Expression::Identifier(name) = self.function
            && name.is_local()
            && get_bare_name_variable_id(name, context.resolved_names).is_none()
            && report_keyword_in_another_case(context, name.value(), name.span())
        {
            artifacts.set_expression_type(self, get_mixed());

            return Ok(());
        }

        let mut template_result = TemplateResult::default();
        let (invocation_targets, encountered_invalid_targets) =
            resolve_targets(context, block_context, artifacts, self.function, &mut template_result)?;

        analyze_invocation_targets(
            context,
            block_context,
            artifacts,
            template_result,
            invocation_targets,
            InvocationArgumentsSource::ArgumentList(&self.argument_list),
            self.span(),
            None,
            encountered_invalid_targets,
            false,
            false,
            false, // object_has_nullsafe_null - not applicable for function calls
        )?;

        if let Some(callee_type) = artifacts.get_rc_expression_type(self.function).cloned()
            && is_refused_type(&callee_type)
        {
            artifacts.set_rc_expression_type(self, callee_type);
        }

        Ok(())
    }
}

/// Analyzes PHP#'s `f?.(x)`, spec section 14.4, as a call of the function `f` holds when it is not null: the arguments
/// are checked against its signature, the result can also be `null`, and a function that is never null makes `?.`
/// redundant.
pub(super) fn analyze_null_safe_function_call<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    call: &NullSafeFunctionCall<'arena>,
) -> Result<(), AnalysisError> {
    let was_inside_call = block_context.flags.inside_call();
    block_context.flags.set_inside_call(true);
    call.function.analyze(context, block_context, artifacts)?;
    block_context.flags.set_inside_call(was_inside_call);

    let function_type = artifacts.get_expression_type(call.function).cloned().unwrap_or_else(get_mixed);
    check_redundant_nullsafe(context, call.question_mark_dot, call.function, &function_type, true);
    let given_by = returned_by(context, artifacts, call.function);

    analyze_through_value(
        context,
        block_context,
        artifacts,
        call.function,
        true,
        call.span(),
        |context, block_context, artifacts| {
            let mut template_result = TemplateResult::default();
            let (targets, encountered_invalid_targets) = resolve_callable_targets(
                context,
                &function_type.to_non_nullable(),
                call.function.span(),
                given_by.as_deref().map_or(Given::Other, Given::Call),
                &mut template_result,
            );

            analyze_invocation_targets(
                context,
                block_context,
                artifacts,
                template_result,
                targets,
                InvocationArgumentsSource::ArgumentList(&call.argument_list),
                call.span(),
                None,
                encountered_invalid_targets,
                false,
                false,
                false,
            )
        },
    )
}

/// Analyzes `call` with `analyze`, between the function call hooks. A hook before it may skip the analysis and give
/// the call its type, and the hooks after it see the analyzed call.
pub(super) fn analyze_with_function_call_hooks<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    call: &NamedCall<'_, 'arena>,
    analyze: impl FnOnce(
        &mut Context<'ctx, 'arena>,
        &mut BlockContext<'ctx>,
        &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError>,
) -> Result<(), AnalysisError> {
    if !context.plugin_registry.has_function_call_hooks() {
        return analyze(context, block_context, artifacts);
    }

    let mut hook_context = HookContext::new(context, block_context, artifacts);
    let result = context.plugin_registry.before_function_call(call, &mut hook_context)?;
    for reported in hook_context.take_issues() {
        context.collector.report_with_code(reported.code, reported.issue);
    }

    match result {
        ExpressionHookResult::Continue => {}
        ExpressionHookResult::Skip => {
            return Ok(());
        }
        ExpressionHookResult::SkipWithType(ty) => {
            artifacts.set_expression_type(&call.span, ty);
            return Ok(());
        }
    }

    analyze(context, block_context, artifacts)?;

    let mut hook_context = HookContext::after_call(context, block_context, artifacts, call.span);
    context.plugin_registry.after_function_call(call, &mut hook_context)?;
    for reported in hook_context.take_issues() {
        context.collector.report_with_code(reported.code, reported.issue);
    }

    Ok(())
}

/// Analyzes `Name.member(…)` as a call of the plain PHP function `function`, which
/// [`crate::utils::names::namespace_function_name`] found. Only a `.sharp` file writes the call.
pub(super) fn analyze_namespace_function_call<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    call: &MethodCall<'arena>,
    function: Word,
) -> Result<(), AnalysisError> {
    let target = get_function_like_target_with_skip(
        context,
        FunctionLikeIdentifier::Function(function),
        None,
        call.method.span(),
        None,
        block_context.known_functions.contains(&ascii_lowercase_word(function.as_bytes())),
    );
    let metadata = target.as_ref().and_then(InvocationTarget::get_function_like_metadata);
    if let Some(metadata) = metadata {
        check_function_use(context, block_context, metadata, function, call.method.span());
    }

    analyze_invocation_targets(
        context,
        block_context,
        artifacts,
        TemplateResult::default(),
        target.into_iter().collect(),
        InvocationArgumentsSource::ArgumentList(&call.argument_list),
        call.span(),
        None,
        false,
        false,
        false,
        false,
    )?;
    if let Some(metadata) = metadata {
        report_argument_by_reference(context, call, metadata);
    }

    Ok(())
}

/// Refuses a PHP# call that gives a plain PHP function an argument it takes by reference, as `Pdf.fill(pages)` for a
/// `fill(array &$pages)`, which would change `pages`: PHP# passes every argument by value. The standard library alone
/// passes one, to give its methods, as `Regex.match`, the results PHP gives only that way.
fn report_argument_by_reference(context: &mut Context<'_, '_>, call: &MethodCall<'_>, metadata: &FunctionLikeMetadata) {
    if context.source_file.is_standard_library {
        return;
    }

    let parameters = &metadata.parameters;
    let Some(argument) = call.argument_list.arguments.iter().enumerate().find_map(|(index, argument)| {
        let parameter = match argument {
            Argument::Named(named) => parameters
                .iter()
                .find(|parameter| parameter.name.0.as_bytes().strip_prefix(b"$") == Some(named.name.value)),
            Argument::Positional(_) => {
                parameters.get(index).or_else(|| parameters.last().filter(|last| last.flags.is_variadic()))
            }
        }?;

        parameter.flags.is_by_reference().then(|| argument.value())
    }) else {
        return;
    };

    let written = quoted_source(context, call.object.span().join(call.method.span()));
    let given = quoted_source(context, argument.span());
    let message = format!(
        "`{written}` changes the variable it is given, and PHP# passes every argument by value, so `{given}` can't go there."
    );
    context.collector.report_with_code(
        IssueCode::InvalidPassByReference,
        Issue::error(message).with_annotation(Annotation::primary(argument.span()).with_message("Passed by value.")),
    );
}

pub(super) fn resolve_targets<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    expression: &Expression<'arena>,
    template_result: &mut TemplateResult,
) -> Result<(Vec<InvocationTarget<'ctx>>, bool), AnalysisError> {
    if let Expression::Identifier(function_name) = expression
        && let Some(variable_id) = get_bare_name_variable_id(function_name, context.resolved_names)
    {
        // A PHP# call of a local, `f(x)`, calls the closure the local holds, as PHP's `$f($x)` does.
        let local_type = read_variable(context, block_context, artifacts, variable_id.as_bytes(), function_name.span());
        artifacts.set_rc_expression_type(expression, local_type);
    } else if let Expression::Identifier(function_name) = expression
        && context.dialect.is_sharp()
        && is_written(context, function_name)
    {
        // PHP# has no top-level functions, spec section 8, so a bare call that names no local calls nothing: a plain
        // PHP function is called through its namespace, and a bare call of one is the error a misspelled name gets.
        if let Some(member) = bare_member_call(context, block_context, word(function_name.value())) {
            context.collector.report_with_code(
                IssueCode::NonExistentFunction,
                Issue::error(member)
                    .with_annotation(Annotation::primary(function_name.span()).with_message("Used here.")),
            );
        } else {
            let function = FunctionLikeIdentifier::Function(word(function_name.value()));
            report_missing_function(context, &function, function_name.span());
        }

        return Ok((vec![], true));
    } else if let Expression::Identifier(function_name) = expression {
        let name = word(context.resolved_names.get(function_name));
        let unqualified_name = word(function_name.value());

        let identifier = FunctionLikeIdentifier::Function(name);
        let alternative = if function_name.is_local() && unqualified_name != name {
            Some(FunctionLikeIdentifier::Function(unqualified_name))
        } else {
            None
        };

        let lowercased_name = ascii_lowercase_word(name.as_bytes());
        let skip_error = block_context.known_functions.contains(&lowercased_name);

        let target =
            get_function_like_target_with_skip(context, identifier, alternative, expression.span(), None, skip_error);

        if let Some(metadata) = target.as_ref().and_then(InvocationTarget::get_function_like_metadata) {
            check_function_use(context, block_context, metadata, name, function_name.span());
        }

        return Ok(if let Some(t) = target { (vec![t], false) } else { (vec![], false) });
    } else {
        let was_inside_call = block_context.flags.inside_call();
        block_context.flags.set_inside_call(true);
        expression.analyze(context, block_context, artifacts)?;
        block_context.flags.set_inside_call(was_inside_call);
    }

    let Some(expression_type) = artifacts.get_expression_type(expression) else {
        return Ok((vec![], false));
    };
    let given_by = returned_by(context, artifacts, expression);

    Ok(resolve_callable_targets(
        context,
        &expression_type.clone(),
        expression.span(),
        given_by.as_deref().map_or(Given::Other, Given::Call),
        template_result,
    ))
}

/// The method or function whose result `expression` is, as code names it, `Legacy.doubler` for `Legacy.doubler()`,
/// when the analysis resolved the call to one.
pub(crate) fn returned_by(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    expression: &Expression<'_>,
) -> Option<String> {
    let span = expression.unparenthesized().span();
    artifacts.call_targets.get(&(span.start.offset, span.end.offset))?.iter().find_map(|target| match target {
        CallTarget::FunctionLike { callee, .. } => Some(display_function_like_identifier(context, callee)),
        CallTarget::MagicMethod { .. }
        | CallTarget::Property { .. }
        | CallTarget::Element { .. }
        | CallTarget::Member { .. }
        | CallTarget::Unknown { .. } => None,
    })
}

/// Reports a call of `function` by `used_name` in a casing other than its declared one, and a call of a function marked
/// `@experimental`: the checks PHP's `name(…)` and PHP#'s `Pdf.render(…)` both get at `span`.
fn check_function_use(
    context: &mut Context<'_, '_>,
    block_context: &BlockContext<'_>,
    function: &FunctionLikeMetadata,
    used_name: Word,
    span: Span,
) {
    crate::utils::casing::check_function_casing_with_metadata(context, function, used_name, span);
    crate::utils::experimental::check_experimental_function_with_metadata(context, block_context, function, span);
}

/// What gives a called function value, which decides whether PHP# knows the effects of a function plain PHP gives,
/// spec section 21.
pub(crate) enum Given<'name> {
    /// A property, whose class's `extern` line states the effects of each of its members when plain PHP declares it.
    Property,
    /// The result of the method or function code names, as `Legacy.doubler`, whose `extern` line states its type.
    Call(&'name str),
    /// Any other value, as a local's or a parameter's.
    Other,
}

/// The `extern` line that states the type of a function plain PHP gives, spec section 21, written with
/// `function_type`: the line of the method or function `given` names, of a plain PHP method that returns a property's
/// function, since a property has no line of its own, or of the plain PHP that gives any other value.
pub(crate) fn stated_type_line(given: &Given<'_>, function_type: &str) -> String {
    match given {
        Given::Call(given_by) => {
            format!("the `extern` line of `{given_by}`, as in `extern {function_type} {given_by}() uses none;`")
        }
        Given::Property => format!(
            "the `extern` line of a plain PHP method that returns it, as `extern {function_type} Legacy.doubler() uses none;` states a method's"
        ),
        Given::Other => format!(
            "the `extern` line of the plain PHP that gives it, as `extern {function_type} Legacy.doubler() uses none;` states a method's"
        ),
    }
}

/// The targets a call of a value of `expression_type` runs: the function a closure or a callable names, or the
/// callable's signature. Reports a value that cannot be called, and returns whether one was found. A function plain
/// PHP gives is one, unless it is a property's, as `given` says.
pub(super) fn resolve_callable_targets<'ctx>(
    context: &mut Context<'ctx, '_>,
    expression_type: &TUnion,
    span: Span,
    given: Given<'_>,
    template_result: &mut TemplateResult,
) -> (Vec<InvocationTarget<'ctx>>, bool) {
    let mut encountered_invalid_targets = false;
    let mut targets = vec![];
    for atomic in expression_type.types.as_ref() {
        if (atomic.is_null() && expression_type.ignore_nullable_issues())
            || (atomic.is_false() && expression_type.ignore_falsable_issues())
            || matches!(atomic, TAtomic::Error)
        {
            continue;
        }

        if let Some(callable) = cast_atomic_to_callable(atomic, context.codebase, Some(template_result)) {
            match callable.as_ref() {
                // Spec section 21: a function plain PHP gives has no PHP# type, which states its effects, so a call of
                // it is refused until an `extern` line states one.
                TCallable::Signature(callable_signature)
                    if context.dialect.is_sharp()
                        && !matches!(given, Given::Property)
                        && callable_signature.effects.is_none()
                        && callable_signature.get_source().is_none() =>
                {
                    report_unknown_function_type(context, span, &given);
                    encountered_invalid_targets = true;
                }
                TCallable::Signature(callable_signature) => {
                    // An extension method's value takes the method's arguments after its receiver, spec section 14.3,
                    // so its own signature checks the call.
                    if let Some(id) = callable_signature.get_source()
                        && !context
                            .codebase
                            .get_function_like(&id)
                            .is_some_and(|metadata| metadata.flags.is_extension_method())
                        && let Some(target) = get_function_like_target(
                            context,
                            id,
                            None,
                            span,
                            if context
                                .codebase
                                .get_function_like(&context.codebase.get_declaring_function_like_identifier(&id))
                                .and_then(|metadata| metadata.return_type_metadata.as_ref())
                                .is_some_and(|metadata| contains_parameter_variable(&metadata.type_union))
                            {
                                None
                            } else {
                                callable_signature.return_type.clone()
                            },
                        )
                    {
                        targets.push(target);
                        continue;
                    }

                    targets.push(InvocationTarget::Callable {
                        signature: callable_signature.clone(),
                        effective_signature: None,
                        span,
                        source: callable_signature.get_source(),
                    });
                }
                TCallable::Alias(id) => {
                    if let Some(t) = get_function_like_target(context, *id, None, span, None) {
                        targets.push(t);
                    } else {
                        encountered_invalid_targets = true;
                    }
                }
            }
        } else if atomic.can_be_callable() {
            targets.push(InvocationTarget::Callable {
                signature: TCallableSignature::mixed(false),
                effective_signature: None,
                span,
                source: None,
            });
        } else if context.dialect.is_sharp() {
            // Spec sections 14.1 and 14.4: any expression that gives a function is called, and one that may be null is
            // called with `?.(…)`.
            let written = quoted_source(context, span);
            let message = if atomic.is_null() && expression_type.types.iter().any(|other| !other.is_null()) {
                format!("`{written}` may be null: call it as `{written}?.(…)`.")
            } else {
                format!(
                    "Only a function value is called with `(…)`, and `{written}` is `{}`.",
                    display_atomic(context, atomic)
                )
            };
            context.collector.report_with_code(
                IssueCode::InvalidCallable,
                Issue::error(message).with_annotation(Annotation::primary(span).with_message("Called here.")),
            );

            encountered_invalid_targets = true;
        } else {
            let type_name = display_atomic(context, atomic);

            context.collector.report_with_code(
                IssueCode::InvalidCallable,
                Issue::error(format!(
                    "Expression of type `{type_name}` cannot be called as a function or method.",
                ))
                .with_annotation(
                    Annotation::primary(span)
                        .with_message(format!("This expression (type `{type_name}` ) is not a valid callable"))
                )
                .with_note("To be callable, an expression must resolve to a function name (string), a Closure, an invocable object (object with `__invoke` method), or an array representing a static/instance method.")
                .with_help("Ensure the expression evaluates to a callable type. If it's a variable, check its assigned type. If it's a string, ensure it's a defined function name or valid callable array syntax.".to_string()),
            );

            encountered_invalid_targets = true;
        }
    }

    (targets, encountered_invalid_targets)
}

/// Refuses the call at `span` of a function plain PHP gives, whose type and effects no `extern` line states, spec
/// section 21, naming the line that states them when the function is the result of a call `given` names.
fn report_unknown_function_type(context: &mut Context<'_, '_>, span: Span, given: &Given<'_>) {
    let written = quoted_source(context, span);
    let line = stated_type_line(given, "Function<int(int) uses none>");

    context.collector.report_with_code(
        IssueCode::InvalidCallable,
        Issue::error(format!("The type of `{written}`'s function is unknown, so it is never called."))
            .with_annotation(Annotation::primary(span).with_message("Called here."))
            .with_note(
                "Plain PHP gives a function no PHP# type, so its parameters, its result and its effects are unknown.",
            )
            .with_help(format!("State its type on {line}.")),
    );
}

/// Spec section 4 writes every member as `this.m()` or `Class.m()`, so a bare call is the global function's. When the
/// enclosing class declares a method of that name, returns the message that names the member call to write. When it
/// states a law of that name, spec section 28, a law's body writes the call through the class name, as a static
/// method's, and any other code is refused the call, for the call that finds no function.
fn bare_member_call(context: &Context<'_, '_>, block_context: &BlockContext<'_>, name: Word) -> Option<String> {
    let class = block_context.scope.get_class_like()?;
    if let Some(law) = class.laws.get(&class.method_key(name)) {
        return Some(if block_context.flags.inside_law_body() {
            format!(
                "Write `{}()`: a static method reaches the members of its class through the class name.",
                display_code_member(context, class.original_name, law.original_name)
            )
        } else {
            uncallable_law(context, class, law, law.span).message
        });
    }
    // A name in another case names the method too, since the message writes the call as declared.
    let method = context
        .codebase
        .get_method(class.name, name)
        .map(|method| method.original_name)
        .or_else(|| context.codebase.get_method_name_in_another_case(class.name, name))?;

    Some(if block_context.scope.is_static() {
        format!(
            "Write `{}()`: a static method reaches the members of its class through the class name.",
            display_code_member(context, class.original_name, method)
        )
    } else {
        format!("Write `this.{method}()`: members of the same object are always written with `this.`.")
    })
}

/// Whether the source holds `name` where it stands, as every name code writes does. The PHP a pattern runs as calls
/// PHP's type tests by name, as `is_string` at the type `string`, spec section 21, and no source writes those names.
fn is_written(context: &Context<'_, '_>, name: &Identifier<'_>) -> bool {
    context.source_file.sharp_source().get(name.span().to_range_usize()).is_some_and(|written| written == name.value())
}
