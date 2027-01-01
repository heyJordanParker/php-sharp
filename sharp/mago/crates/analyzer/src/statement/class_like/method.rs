use mago_codex::context::ScopeContext;
use mago_codex::ttype::wrap_atomic;
use mago_database::script::is_of_a_package;
use mago_word::Word;
use mago_word::concat_word;
use mago_word::word;
use std::rc::Rc;

use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::ttype::TType;
use mago_codex::ttype::TypeRef;
use mago_codex::ttype::add_optional_union_type;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::union::TUnion;

use mago_codex::metadata::attribute::AttributeMetadata;
use mago_codex::metadata::attribute::ConstantExpression;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_names::EXPORT;
use mago_names::IMPORT;
use mago_names::binding::MethodParts;
use mago_names::binding::php_method_name;
use mago_names::display_sharp_member;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Extension;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::Indexer;
use mago_syntax::cst::LocalIdentifier;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::ModifierSequenceExt;
use mago_syntax::cst::NamedConstructor;
use mago_syntax::cst::Operator;
use mago_syntax::cst::Property;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::effects;
use crate::effects::Body;
use crate::effects::check::check_declaration_uses;
use crate::effects::check::is_a_types_parse;
use crate::error::AnalysisError;
use crate::expression::call::static_method_call::analyze_static_method_call;
use crate::expression::composite_string::TextMethodFault;
use crate::expression::composite_string::text_method_fault;
use crate::external::Listing;
use crate::plugin::hook::StaticCall;
use crate::resolver::extension::collection_member_hiding;
use crate::statement::attributes::AttributeTarget;
use crate::statement::attributes::analyze_attributes;
use crate::statement::class_like::migration_signature;
use crate::statement::function_like::FunctionLikeBody;
use crate::statement::function_like::add_parameter_types_to_context;
use crate::statement::function_like::analyze_function_like_when;
use crate::statement::function_like::analyze_parameter_default;
use crate::statement::function_like::check_unused_function_template_parameters;
use crate::statement::function_like::get_this_type;
use crate::statement::function_like::record_signature_types;
use crate::statement::function_like::rejected_nullable_parameter;
use crate::statement::function_like::report_signature_refinements;
use crate::statement::function_like::report_undefined_bound_types;
use crate::statement::function_like::unused_parameter;
use crate::statement::function_like::unused_parameter::utils::is_variable_used_in_expression;
use crate::utils::missing_type_hints;
use crate::utils::names::display_class_like_name;
use crate::utils::names::display_member;
use crate::utils::names::display_missing_imports;
use crate::utils::names::display_sharp_type;
use crate::utils::names::display_type;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for Method<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        let method = MethodParts::of_method(self);
        check_method_name(self, context, block_context);

        let class = analyze_method(
            &method,
            self.initializer.as_ref(),
            word(self.name.value),
            context,
            block_context,
            artifacts,
        )?;
        if let Some(class) = class
            && context.dialect.is_sharp()
            && self.name.value == b"toString"
        {
            check_to_string(context, class, self.name.span);
        }

        Ok(())
    }
}

/// Refuses a PHP# `toString()`, declared at `name` in `class`, that is not `string toString()`, spec section 18: an
/// instance method with no required parameter that returns `string`. A template shows a value by the text it returns,
/// and so does every conversion of the value to text, which calls it with no arguments.
fn check_to_string(context: &mut Context<'_, '_>, class: &ClassLikeMetadata, name: Span) {
    let Some(method) = context.codebase.get_method(class.name, word("toString")) else {
        unreachable!("the codex scans each method the analyzer analyzes");
    };
    let Some(fault) = text_method_fault(method) else {
        return;
    };

    let member = display_sharp_member(display_class_like_name(context, class.name), "toString()");
    let (code, message) = match fault {
        TextMethodFault::Static => (
            IssueCode::IncompatibleStaticModifier,
            format!("`{member}` is `static`, and PHP# shows a value as text by calling `toString()` on it."),
        ),
        TextMethodFault::Requires(parameter) => (
            IssueCode::IncompatibleParameterCount,
            format!(
                "`{member}` needs `{}`, and PHP# shows a value as text by calling `toString()` with no arguments.",
                mago_bytes::BytesDisplay(parameter)
            ),
        ),
        TextMethodFault::Returns(returned) => (
            IssueCode::IncompatibleReturnType,
            format!(
                "`{member}` returns `{}`, and PHP# shows a value as text by the `string` its `toString()` returns.",
                display_sharp_type(context, returned)
            ),
        ),
    };
    context.collector.report_with_code(
        code,
        Issue::error(message).with_annotation(Annotation::primary(name).with_message("Declared here.")).with_help(
            "Declare it as `string toString()`: an instance method with no required parameter that returns `string`.",
        ),
    );
}

/// Warns on a PHP# method named out of camel case, spec section 24, unless it keeps a parent's name: a plain PHP class's
/// or interface's, or a PHP# interface's, which takes no `override`. The constructor, the one method without a return
/// type, carries its class's name, and semantics reports a `__Something__` name. What a package from npm exports keeps
/// the package's own name.
fn check_method_name(method: &Method<'_>, context: &mut Context<'_, '_>, block_context: &BlockContext<'_>) {
    let name = method.name.value;
    if !context.dialect.is_sharp()
        || method.return_type_hint.is_none()
        || name.starts_with(b"__")
        || mago_casing::is_camel_case(name)
        || is_of_a_package(&context.source_file.name)
        || block_context
            .scope
            .get_class_like()
            .is_some_and(|class| context.codebase.method_is_overriding(class.name, word(name)))
    {
        return;
    }

    context.collector.report_with_code(
        IssueCode::MethodNameCase,
        Issue::warning(format!("Method name `{}` should be in camel case.", mago_bytes::BytesDisplay(name)))
            .with_annotation(Annotation::primary(method.name.span).with_message("Named here."))
            .with_help(format!("Rename it `{}`.", mago_bytes::BytesDisplay(&mago_casing::to_camel_case(name)))),
    );
}

/// A PHP# operator analyzes as the static method it runs as, such as `op_Equality`. A class that declares `==` needs a
/// `public int hash()`, its own or a parent's, so equal values hash alike. An operator a class cannot declare, which
/// semantics refuses, is no method.
impl<'ast, 'arena> Analyzable<'ast, 'arena> for Operator<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        let Some(method) = MethodParts::of_operator(self) else {
            return Ok(());
        };

        let member = concat_word!(b"operator ", self.symbol.as_bytes());
        if let Some(class) = analyze_method(&method, None, member, context, block_context, artifacts)?
            && matches!(self.symbol, BinaryOperator::Equal(_))
        {
            check_hash(context, class, self.operator.span);
        }

        Ok(())
    }
}

/// A PHP# indexer analyzes each of its accessors as the `ArrayAccess` method it runs as, `offsetGet` or `offsetSet`,
/// spec section 6. An accessor semantics refuses has none.
impl<'ast, 'arena> Analyzable<'ast, 'arena> for Indexer<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        for accessor in &self.accessors {
            let Some(method) = MethodParts::of_indexer_accessor(context.arena, self, accessor) else {
                continue;
            };
            let member = concat_word!(b"this[] ", accessor.name.value);
            analyze_method(&method, None, member, context, block_context, artifacts)?;
        }

        Ok(())
    }
}

/// A PHP# named constructor analyzes as the static method it runs as, spec section 9.1. Its `: this(…)` creates the
/// object with the main constructor, and its body runs on that object.
impl<'ast, 'arena> Analyzable<'ast, 'arena> for NamedConstructor<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        let method = MethodParts::of_named_constructor(self);

        analyze_method(&method, self.initializer.as_ref(), word(self.name.value), context, block_context, artifacts)
            .map(|_| ())
    }
}

/// A PHP# extension's methods and computed properties analyze as the static methods they run as, spec section 26, each
/// with the extension's receiver as its first parameter. Semantics refuses every other member.
impl<'ast, 'arena> Analyzable<'ast, 'arena> for Extension<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        for member in &self.members {
            let method = match member {
                ClassLikeMember::Method(method) => MethodParts::of_extension_method(context.arena, self, method),
                ClassLikeMember::Property(Property::Computed(property)) => {
                    MethodParts::of_extension_property(context.arena, self, property)
                }
                _ => None,
            };

            if let Some(method) = method
                && let Some(class) =
                    analyze_method(&method, None, word(method.name), context, block_context, artifacts)?
            {
                check_hidden_member(context, class, &method);
            }
        }

        Ok(())
    }
}

/// Reports an extension member named like a real member its receiver's class declares or inherits, or like a method
/// its `List`, `Map` or `Set` receiver has, spec section 26, as
/// [`mago_codex::metadata::CodebaseMetadata::get_classes_hidden_by_extension`] finds them: the real member always wins,
/// so the extension member never runs. On a union receiver, only when every part that is not `null` has the member. A
/// class's `__call` and `__get` declare no member, so the extension runs in their place.
fn check_hidden_member(context: &mut Context<'_, '_>, class: &ClassLikeMetadata, member: &MethodParts<'_, '_>) {
    let extension = MethodIdentifier::new(class.name, class.method_key(word(member.name)));
    let Some(receiver) = context
        .codebase
        .get_method_by_id(&extension)
        .and_then(|metadata| metadata.parameters.first())
        .and_then(|receiver| receiver.get_type_metadata())
    else {
        return;
    };
    // The member runs on a part of the receiver that declares none, so only a receiver whose every part that is not
    // `null` declares it hides the member for good.
    // A `List`'s members are the standard library's, which hide another of their name as a real member does.
    let library = class.name.as_bytes().get(..6).is_some_and(|root| root.eq_ignore_ascii_case(b"sharp\\"));
    let mut parts = Vec::new();
    for part in receiver.type_union.to_non_nullable().types.iter() {
        let part = TUnion::from_atomic(part.clone());
        let hidden = context
            .codebase
            .get_classes_hidden_by_extension(&part, word(member.name))
            .first()
            .copied()
            .or_else(|| (!library).then(|| collection_member_hiding(context, &part, member.name)).flatten());
        let Some(class) = hidden else {
            return;
        };
        parts.push((format!("`{}`", display_type(context, &part)), class));
    }
    parts.sort();
    let Some(((last, declaring_class), rest)) = parts.split_last() else {
        unreachable!("`to_non_nullable` leaves a receiver at least one part, `never` where it held only `null`");
    };

    let name = mago_bytes::BytesDisplay(member.name);
    let property = [b"$", member.name].concat();
    let codebase = context.codebase;
    let real_member = if codebase.property_exists(*declaring_class, word(&property))
        || codebase.magic_property_exists(*declaring_class, word(&property))
    {
        name.to_string()
    } else {
        format!("{name}()")
    };
    let receiver = match rest {
        [] => format!("{last} already declares"),
        _ => {
            let rest: Vec<&str> = rest.iter().map(|(part, _)| part.as_str()).collect();
            format!("{} and {last} already declare", rest.join(", "))
        }
    };
    context.collector.report_with_code(
        IssueCode::DuplicateDefinition,
        Issue::error(format!("{receiver} `{real_member}`, so this extension member never runs."))
            .with_annotation(Annotation::primary(member.name_span).with_message("Declared here."))
            .with_help("Rename the extension member."),
    );
}

/// Analyzes a method, which messages name as `member` of its class, and returns its class when the method was
/// analyzed. A PHP# constructor's `initializer` runs before its body.
fn analyze_method<'ctx, 'ast, 'arena>(
    method: &MethodParts<'ast, 'arena>,
    initializer: Option<&'ast ConstructorInitializer<'arena>>,
    member: Word,
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
) -> Result<Option<&'ctx ClassLikeMetadata>, AnalysisError> {
    let name = method.name;

    analyze_attributes(context, block_context, artifacts, method.attribute_lists.as_slice(), AttributeTarget::Method)?;

    let Some(class_like_metadata) = block_context.scope.get_class_like() else {
        tracing::error!("Attempted to analyze method `{}` without class-like context.", mago_bytes::BytesDisplay(name));

        return Ok(None);
    };

    let method_name = word(name);
    let method_name_key = class_like_metadata.method_key(word(name));
    if context.settings.diff
        && context.codebase.safe_symbol_members.contains(&(class_like_metadata.name, method_name_key))
    {
        return Ok(None);
    }

    let Some(method_metadata) =
        context.codebase.get_method_by_id(&MethodIdentifier::new(class_like_metadata.name, method_name_key))
    else {
        tracing::error!(
            "Failed to find method metadata for `{}` in class `{}`.",
            mago_bytes::BytesDisplay(name),
            class_like_metadata.original_name
        );

        return Ok(None);
    };

    // Skip duplicate methods; semantics reports the error
    if method_metadata.span != method.span {
        return Ok(None);
    }

    // Spec section 29 keeps native bodies to the standard library's classes under `Sharp\`. The engine compiles the
    // library from `vendor/` as any other code, so only the analyzer knows the file's package.
    if method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Extern(_)))
        && !(context.source_file.is_standard_library && class_like_metadata.name.as_bytes().starts_with(b"Sharp\\"))
    {
        context.collector.report_with_code(
            IssueCode::NativeBodyOutsideLibrary,
            Issue::error(format!(
                "Only the standard library declares native bodies: give `{}` a body.",
                mago_bytes::BytesDisplay(name)
            ))
            .with_annotation(Annotation::primary(method.name_span).with_message("Declared `extern` here."))
            .with_note("A native body is compiled into the PHP# engine, which ships only the standard library's."),
        );
    }

    let condition = method.condition.map(|condition| condition.expression);
    if context.dialect.is_sharp() {
        check_mcp_tool(context, class_like_metadata, method_metadata, method.name_span);
        check_interop_name(context, artifacts, class_like_metadata.name, method_metadata, IMPORT, "Import");
        check_interop_name(context, artifacts, class_like_metadata.name, method_metadata, EXPORT, "Export");
    }

    if context.dialect.is_sharp() && matches!(method.body, MethodBody::Abstract(_)) {
        check_declaration_uses(context, class_like_metadata, method_metadata, method.name_span);
        // A method without a body runs no analysis of its own, which records the types its hints write and reports
        // its bounds' missing types.
        record_signature_types(artifacts, method_metadata);
        report_undefined_bound_types(context, &method_metadata.template_types);
        let mut scope = ScopeContext::new(ReferenceOrigin::Symbol((class_like_metadata.name, method_metadata.name)));
        scope.set_class_like(Some(class_like_metadata));
        scope.set_function_like(Some(method_metadata));
        scope.set_static(method.modifiers.contains_static());
        let mut defaults_context = BlockContext::new(scope, context.settings.register_super_globals);
        for (parameter_metadata, parameter) in
            method_metadata.parameters.iter().zip(method.parameter_list.parameters.iter())
        {
            if let Some(default) = &parameter.default_value {
                analyze_parameter_default(
                    context,
                    &mut defaults_context,
                    artifacts,
                    method_metadata,
                    parameter_metadata,
                    default.value,
                )?;
            }
        }
        report_signature_refinements(context, &defaults_context, artifacts, method_metadata);
        if let Some(condition) = condition {
            add_parameter_types_to_context(
                context,
                &mut defaults_context,
                artifacts,
                method_metadata,
                method.parameter_list,
                None,
            )?;
            if !method.modifiers.contains_static() {
                let this = get_this_type(context, class_like_metadata, Some(method_metadata));
                defaults_context.locals.insert(word("$this"), Rc::new(wrap_atomic(TAtomic::Object(this))));
            }
            condition.analyze(context, &mut defaults_context, artifacts)?;
            crate::facts::check_condition(context, artifacts, class_like_metadata, method_metadata, condition);
        }
    }

    if context.dialect.is_sharp()
        && let Some(condition) = condition
    {
        effects::summary::record(
            context,
            artifacts,
            Body::Condition(class_like_metadata.name, method_name_key),
            member,
            method.parameter_list.parameters.iter().map(|parameter| parameter.variable.span).collect(),
            None,
            FunctionLikeBody::Expression(condition),
        );
    }

    let body = match method.body {
        MethodBody::Abstract(_) => None,
        MethodBody::Concrete(block) => Some(FunctionLikeBody::Statements(block.statements.as_slice(), block.span())),
        MethodBody::Expression(body) if method.returns_value => Some(FunctionLikeBody::Expression(body.expression)),
        MethodBody::Expression(body) => Some(FunctionLikeBody::ExpressionStatement(body.expression)),
    };

    if let Some(body) = body {
        let mut scope = ScopeContext::new(ReferenceOrigin::Symbol((class_like_metadata.name, method_metadata.name)));
        scope.set_class_like(Some(class_like_metadata));
        scope.set_function_like(Some(method_metadata));
        scope.set_static(method.modifiers.contains_static());

        let mut method_block_context = BlockContext::new(scope, context.settings.register_super_globals);

        method_block_context.flags.set_collect_initializations(true);

        let method_artifacts = analyze_function_like_when(
            context,
            artifacts,
            &mut method_block_context,
            method_metadata,
            method.parameter_list,
            condition,
            initializer,
            body,
            None,
        )?;

        let method_key = (class_like_metadata.name, method_name_key);

        if context.dialect.is_sharp() {
            effects::summary::record(
                context,
                artifacts,
                Body::Method(class_like_metadata.name, method_name_key),
                member,
                method.parameter_list.parameters.iter().map(|parameter| parameter.variable.span).collect(),
                initializer,
                body,
            );
            if let Some(none) = method.uses_effects().find(|name| name.value == b"none") {
                effects::summary::record_uses_none(
                    artifacts,
                    Body::Method(class_like_metadata.name, method_name_key),
                    none.span,
                );
            }
            effects::check::report_escaping_functions(context, artifacts, method_metadata, method.parameter_list, body);
        }

        if method_metadata.return_from_body.is_some() {
            let mut returned: Option<TUnion> = None;
            for inferred in method_artifacts.inferred_return_types {
                returned = Some(add_optional_union_type((*inferred).clone(), returned.as_ref(), context.codebase));
            }

            if let Some(returned) = returned {
                artifacts.body_returns.insert(method_key, returned);
            }
        }

        artifacts
            .method_initialized_properties
            .insert(method_key, method_block_context.definitely_initialized_properties.clone());

        artifacts.method_calls_this_methods.insert(method_key, method_block_context.definitely_called_methods.clone());

        if method_block_context.flags.calls_parent_constructor() {
            artifacts.method_calls_parent_constructor.insert(method_key, true);
        }

        if !method_metadata.flags.is_unchecked() {
            artifacts.method_reaches_end_of_body.insert(method_key, !method_block_context.flags.has_returned());
        }

        if let Some(parent_initializer_name) = method_block_context.calls_parent_initializer {
            artifacts.method_calls_parent_initializer.insert(method_key, parent_initializer_name);
        }

        let is_overriding = context.codebase.method_is_overriding(class_like_metadata.name, method_name);

        // An override keeps the parameter types of the method it overrides, so only a method that declares its
        // own parameters can drop a `?`.
        if context.dialect.is_sharp() && !is_overriding {
            rejected_nullable_parameter::check_rejected_nullable_parameters(
                context,
                method_metadata,
                method.parameter_list.parameters.as_slice(),
                body,
                &method_block_context,
                artifacts,
            );
        }

        if context.dialect.is_sharp() && is_overriding {
            migration_signature::propose_migration_signature_fix(context, class_like_metadata, method, body);
        }

        if context.settings.find_unused_parameters && !is_overriding {
            // A parameter that `: super(…)` passes on or `when` reads is used.
            let parameters: Vec<FunctionLikeParameter<'arena>> = method
                .parameter_list
                .parameters
                .iter()
                .filter(|parameter| {
                    !initializer.is_some_and(|initializer| {
                        initializer.argument_list.arguments.iter().any(|argument| {
                            is_variable_used_in_expression(argument.value(), context, parameter.variable.name)
                        })
                    }) && !condition.is_some_and(|condition| {
                        is_variable_used_in_expression(condition, context, parameter.variable.name)
                    })
                })
                .cloned()
                .collect();

            unused_parameter::check_unused_params(method_metadata, &parameters, body, context);
        }
    }

    check_unused_function_template_parameters(
        context,
        method_metadata,
        method.name_span,
        "method",
        concat_word!(&class_like_metadata.original_name, "::", &method_name),
        body,
    );

    // Check for missing type hints
    for (i, parameter) in method.parameter_list.parameters.iter().enumerate() {
        missing_type_hints::check_parameter_type_hint(context, Some(class_like_metadata), method_metadata, parameter);

        missing_type_hints::check_imprecise_parameter_type_hint(context, method_metadata, parameter, i);
    }

    missing_type_hints::check_return_type_hint(
        context,
        Some(class_like_metadata),
        method_metadata,
        name,
        method.return_type_hint,
        method.span,
    );

    missing_type_hints::check_imprecise_return_type_hint(context, method_metadata, name, method.return_type_hint);

    Ok(Some(class_like_metadata))
}

/// Spec section 9.1: `: super(…)` runs as PHP's `parent::__construct(…)` before the constructor's body, so its
/// arguments are checked against the base class's constructor, and it counts as the call of that constructor. A base
/// class without a constructor takes `: super()`, which does nothing, and no arguments, as C#'s `object()` does. A named
/// constructor's `: this(…)` creates its object with the main constructor, so its arguments are checked against that
/// constructor. Semantics refuses `: this(…)` on the main constructor and `: super(…)` on a named one.
pub(crate) fn analyze_constructor_initializer<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    initializer: &ConstructorInitializer<'arena>,
) -> Result<(), AnalysisError> {
    let is_named = block_context.scope.get_function_like().is_some_and(|method| method.flags.is_named_constructor());
    let Some(class) = block_context
        .scope
        .get_class_like()
        .filter(|class| initializer.is_super() != is_named && !class.has_incomplete_hierarchy())
    else {
        return Ok(());
    };

    let (receiver, constructed) = if is_named {
        (Expression::Self_(initializer.keyword), Some(class.name))
    } else {
        (Expression::Parent(initializer.keyword), class.direct_parent_class)
    };

    if constructed
        .is_some_and(|constructed| context.codebase.get_declaring_method(constructed, word("__construct")).is_some())
    {
        let method = ClassLikeMemberSelector::Identifier(LocalIdentifier {
            span: initializer.keyword.span,
            value: b"__construct",
        });
        let call = StaticCall {
            class: &receiver,
            method: &method,
            argument_list: &initializer.argument_list,
            span: initializer.span(),
        };

        return analyze_static_method_call(context, block_context, artifacts, call, None);
    }

    if !initializer.argument_list.arguments.is_empty() {
        let message = match constructed {
            Some(base) => {
                format!(
                    "`{}` has no constructor to call: remove the arguments.",
                    display_class_like_name(context, base)
                )
            }
            None => format!(
                "`{}` has no base class to call: remove the arguments.",
                display_class_like_name(context, class.original_name)
            ),
        };

        context.collector.report_with_code(
            IssueCode::TooManyArguments,
            Issue::error(message)
                .with_annotation(Annotation::primary(initializer.argument_list.span()).with_message("Passed here.")),
        );
    }

    initializer.argument_list.analyze(context, block_context, artifacts)
}

/// Spec section 9.1: PHP# has no implicit `super()`, so the constructor of a class whose base class has one calls it
/// with `: super(…)`. A class without a constructor gets one for its initial values that are not constant, which calls
/// the base class's constructor without arguments, so it declares its own when that base class's constructor takes any.
pub(super) fn check_super_call(
    context: &mut Context<'_, '_>,
    class: &ClassLikeMetadata,
    members: &[ClassLikeMember<'_>],
    name_span: Span,
) {
    // Spec section 32: `sharp test` creates a test class with no argument, so a test class's constructor takes only its
    // services and calls no super.
    if context.codebase.is_test_class(class.name) {
        let called = members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if php_method_name(method) == b"__construct" => method.initializer.as_ref(),
            _ => None,
        });
        if let Some(initializer) = called {
            context.collector.report_with_code(
                IssueCode::TestClassSuperCall,
                Issue::error(
                    "`sharp test` creates a test class with no argument, so a test class's constructor calls no super.",
                )
                .with_annotation(Annotation::primary(initializer.span()).with_message("Called here."))
                .with_help("Remove `: super(…)`, and take the class's services as the constructor's parameters."),
            );
        }

        return;
    }
    let (Some(base), Some(constructor_of_base)) =
        (class.direct_parent_class, context.codebase.get_parent_constructor(class.name))
    else {
        return;
    };
    // A struct can't be inherited, which `check_class_like_extends` reports, so its constructor isn't the class's to call.
    if context.codebase.get_class_like(base).is_some_and(|base| base.flags.is_struct()) {
        return;
    }
    let constructor = members.iter().find_map(|member| match member {
        ClassLikeMember::Method(method) if php_method_name(method) == b"__construct" => Some(method),
        _ => None,
    });
    let class_name = display_class_like_name(context, class.original_name);
    let base_name = display_class_like_name(context, base);
    let type_parameters: Vec<&[u8]> = class.template_types.keys().map(|name| name.as_bytes()).collect();

    match constructor {
        Some(constructor) if constructor.initializer.is_none() => {
            context.collector.report_with_code(
                IssueCode::MissingSuperCall,
                Issue::error(format!("`{class_name}`'s constructor must call `{base_name}`'s with `: super(…)`."))
                    .with_annotation(Annotation::primary(constructor.name.span).with_message("Declared here.")),
            );
        }
        None if !constructor_of_base.parameters.is_empty()
            && members.iter().any(|member| {
                matches!(member, ClassLikeMember::Property(property) if property.runs_in_constructor(&type_parameters))
            }) =>
        {
            let mut parameters = Vec::new();
            let mut arguments = Vec::new();
            let mut classes = Vec::new();
            for parameter in &constructor_of_base.parameters {
                let hint = parameter.get_type_metadata().map(|hint| &hint.type_union);
                let default = match parameter.get_default_type() {
                    Some(default) => match written_default(&default.type_union, hint) {
                        Some(default) => format!(" = {default}"),
                        // PHP passes this default and every one after it, so the constructor leaves them out.
                        None => break,
                    },
                    None => String::new(),
                };
                let name =
                    String::from_utf8_lossy(mago_bytes::trim_start_byte(parameter.get_name().0.as_bytes(), b'$'));
                let spread = if parameter.flags.is_variadic() { "..." } else { "" };
                let written_hint = match hint {
                    Some(hint) => {
                        classes.extend(hint.get_all_child_nodes().into_iter().filter_map(|node| match node {
                            TypeRef::Atomic(TAtomic::Object(object)) => object.get_name(),
                            _ => None,
                        }));

                        display_type(context, hint)
                    }
                    None => "Any?".to_owned(),
                };
                parameters.push(format!("{written_hint} {spread}{name}{default}"));
                arguments.push(format!("{spread}{name}"));
            }
            let imports =
                display_missing_imports(context, classes).map(|imports| format!(" {imports}")).unwrap_or_default();

            context.collector.report_with_code(
                IssueCode::MissingSuperCall,
                Issue::error(format!(
                    "`{class_name}` must declare a constructor that calls `{base_name}`'s with `: super(…)`."
                ))
                .with_annotation(Annotation::primary(name_span).with_message("Declared here."))
                .with_note(format!(
                    "`{base_name}`'s constructor takes arguments, and `{class_name}`'s initial values run in its constructor."
                ))
                .with_help(format!(
                    "Write `public {class_name}({}) : super({}) {{ }}`.{imports}",
                    parameters.join(", "),
                    arguments.join(", ")
                )),
            );
        }
        _ => {}
    }
}

/// Spec sections 10 and 31: the engine reads a field of a type through the type's own `parse` and takes its failure as
/// a value, so a static `parse` a PHP# type declares is `static Result<Self, ParseError> parse(Any? value)`, and any
/// other is refused at its declaration. The standard library declares its own, as `Int.parse(string text, int radix)`,
/// and a static class is no type of a field.
pub(super) fn check_own_parse(
    context: &mut Context<'_, '_>,
    class: &ClassLikeMetadata,
    members: &[ClassLikeMember<'_>],
) {
    if class.name.as_bytes().to_ascii_lowercase().starts_with(b"sharp\\") || class.flags.is_static() {
        return;
    }
    for member in members {
        let ClassLikeMember::Method(method) = member else {
            continue;
        };
        if method.name.value != b"parse" || !method.modifiers.contains_static() {
            continue;
        }
        let Some(metadata) = context.codebase.get_method(class.name, word("parse")) else {
            continue;
        };
        if is_a_types_parse(context.codebase, class, metadata) {
            continue;
        }
        let name = display_class_like_name(context, class.original_name);
        context.collector.report_with_code(
            IssueCode::InvalidParse,
            Issue::error(format!(
                "`{name}.parse` is `static Result<{name}, ParseError> parse(Any? value)`: the engine reads each `{name}` through it."
            ))
                .with_annotation(Annotation::primary(method.name.span).with_message("Declared here."))
                .with_help(format!(
                    "Declare `public static Result<{name}, ParseError> parse(Any? value)`, and return `Result.Err(new ParseError([\"\": problem]))` where the value can't be read, or give a method of another job another name."
                )),
        );
    }
}

/// The default value of a parameter of type `hint` as PHP# code writes it, when the default is a literal PHP# writes
/// alike. An empty PHP array is `[:]` where the parameter is a map.
fn written_default(default: &TUnion, hint: Option<&TUnion>) -> Option<String> {
    if default.is_null() {
        Some("null".to_owned())
    } else if default.is_true() {
        Some("true".to_owned())
    } else if default.is_false() {
        Some("false".to_owned())
    } else if default.is_empty_array() {
        let is_map = hint.and_then(TUnion::get_single_array).is_some_and(|array| !array.is_list());

        Some(if is_map { "[:]" } else { "[]" }.to_owned())
    } else if let Some(int) = default.get_single_literal_int_value() {
        Some(int.to_string())
    } else {
        default
            .get_single_literal_string_value()
            .and_then(|string| std::str::from_utf8(string).ok())
            .filter(|string| !string.contains(['\\', '"', '$', '{']))
            .map(|string| format!("\"{string}\""))
    }
}

/// Reports `class`'s `operator ==`, declared at `operator`, when neither `class` nor a parent declares a
/// `public int hash()`, which equal values need to hash alike. A struct has no parent, so its fix names it alone, and
/// an interface writes its members bare, as `int hash()`.
fn check_hash(context: &mut Context<'_, '_>, class: &ClassLikeMetadata, operator: Span) {
    let has_hash = context.codebase.get_declaring_method(class.name, word("hash")).is_some_and(|hash| {
        hash.method_metadata.as_ref().is_some_and(|method| method.visibility.is_public() && !method.is_static)
            && hash.return_type_declaration_metadata.as_ref().is_some_and(|returned| returned.type_union.is_int())
    });
    if has_hash {
        return;
    }

    let class_name = display_class_like_name(context, class.name);
    let or_parent = if class.flags.is_struct() { "" } else { " or a parent" };
    let hash = if class.kind.is_interface() { "int hash()" } else { "public int hash()" };
    context.collector.report_with_code(
        IssueCode::UnimplementedAbstractMethod,
        Issue::error(format!(
            "`{class_name}` declares `operator ==` without `{hash}`: declare it in `{class_name}`{or_parent}, so equal values hash alike."
        ))
        .with_annotation(Annotation::primary(operator).with_message("Declared here.")),
    );
}

/// The PHP function name the interop attribute `mark`, `IMPORT` or `EXPORT`, gives `method`, spec section 23, with the
/// attribute: its argument, a string literal. None for a method without the attribute. Both marks are PHP# class-likes
/// of the standard library, whose key is their exact name, spec section 24, so only that name writes one.
fn interop_name<'method>(
    method: &'method FunctionLikeMetadata,
    mark: &str,
) -> Option<(Option<Word>, &'method AttributeMetadata)> {
    let attribute = method.attributes.iter().find(|attribute| attribute.name.as_bytes() == mark.as_bytes())?;
    let name = match attribute.arguments.first().and_then(|argument| argument.value.as_ref()) {
        Some(ConstantExpression::String(name)) => Some(*name),
        _ => None,
    };

    Some((name, attribute))
}

/// Refuses `[{label}]`, the interop attribute `mark`, spec section 23, on `method` when its argument is no string literal,
/// or when another method of the project carries it with the same name, which PHP, whose function names ignore case,
/// reads as the same function. The refusal names every such method. The file reads the methods that carry the name, so
/// it is analyzed again when one joins or leaves them.
fn check_interop_name(
    context: &mut Context<'_, '_>,
    artifacts: &mut AnalysisArtifacts,
    class: Word,
    method: &FunctionLikeMetadata,
    mark: &str,
    label: &str,
) {
    let Some((name, attribute)) = interop_name(method, mark) else {
        return;
    };
    let Some(name) = name else {
        context.collector.report_with_code(
            IssueCode::InvalidAttributeTarget,
            Issue::error(format!("`[{label}]` takes the name of a PHP function as a string literal."))
                .with_annotation(
                    Annotation::primary(attribute.span).with_message("This names no function as a string literal."),
                )
                .with_help(format!("Write the name in quotes, as `[{label}(\"levenshtein\")]`.")),
        );

        return;
    };
    artifacts.listings.insert(Listing::InteropNamesakes(attribute.name, name));
    let mut others: Vec<String> = context
        .codebase
        .interop_namesakes(attribute.name, name)
        .iter()
        .filter_map(|key| context.codebase.function_likes.get(key).map(|other| (key, other)))
        .filter(|(_, other)| other.span != method.span)
        .map(|((class, _), other)| display_member(context, *class, other.original_name))
        .collect();
    if others.is_empty() {
        return;
    }
    others.sort_unstable();
    let this = display_member(context, class, method.original_name);

    context.collector.report_with_code(
        IssueCode::DuplicateDefinition,
        Issue::error(format!(
            "`[{label}(\"{name}\")]` is on `{this}` and on `{}`, and PHP has one function of a name.",
            others.join("` and on `")
        ))
        .with_annotation(Annotation::primary(attribute.span).with_message("This one is here."))
        .with_help(format!("Keep one `[{label}(\"{name}\")]` in the project.")),
    );
}

/// Spec section 29: an MCP tool takes its arguments as one struct, whose JSON Schema `tools/list` gives and whose
/// `parse` reads a `tools/call`'s arguments, so a method marked `[McpTool]` that takes anything else is refused, as is
/// a name MCP doesn't allow and a name another tool of the class has.
fn check_mcp_tool(
    context: &mut Context<'_, '_>,
    class: &ClassLikeMetadata,
    method: &FunctionLikeMetadata,
    name_span: Span,
) {
    let codebase = context.codebase;
    let Some(tool) = codebase.mcp_tool_name(method) else {
        return;
    };
    let short = |name: &[u8]| {
        let name = mago_bytes::BytesDisplay(name).to_string();

        name.rsplit('\\').next().unwrap_or_default().to_owned()
    };
    let written = format!("{}.{}", short(class.original_name.as_bytes()), short(method.original_name.as_bytes()));

    let allowed = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.');
    if tool.is_empty() || tool.len() > 128 || !tool.iter().all(allowed) {
        context.collector.report_with_code(
            IssueCode::InvalidAttributeTarget,
            Issue::error(format!(
                "`{written}` names its tool `{}`. A tool's name has 1 to 128 of the characters A-Z, a-z, 0-9, `_`, \
                 `-` and `.`.",
                mago_bytes::BytesDisplay(tool)
            ))
            .with_annotation(Annotation::primary(name_span).with_message("Declared here.")),
        );
    }

    // Each pair is reported once: at the class's own method, the one declared later of two of its own.
    let other = class.declaring_method_ids.values().find_map(|id| {
        let other = codebase.get_method(id.get_class_name(), id.get_method_name())?;
        let inherited = !id.get_class_name().as_bytes().eq_ignore_ascii_case(class.name.as_bytes());
        let first = other.original_name != method.original_name
            && (inherited || other.span.start.offset < method.span.start.offset)
            && codebase.mcp_tool_name(other) == Some(tool);
        let holder = codebase.get_class_like(id.get_class_name())?;

        first.then(|| format!("{}.{}", short(holder.original_name.as_bytes()), short(other.original_name.as_bytes())))
    });
    if let Some(other) = other {
        context.collector.report_with_code(
            IssueCode::InvalidAttributeTarget,
            Issue::error(format!(
                "`{other}` and `{written}` are both the tool `{}`. Give one another name.",
                mago_bytes::BytesDisplay(tool)
            ))
            .with_annotation(Annotation::primary(name_span).with_message("Declared here.")),
        );
    }

    let argument = match method.parameters.as_slice() {
        [parameter] => parameter
            .type_metadata
            .as_ref()
            .and_then(|metadata| metadata.type_union.get_single_named_object())
            .and_then(|named| codebase.get_class_like(named.name))
            .filter(|class| class.flags.is_struct()),
        _ => None,
    };
    if let Some(argument) = argument {
        if let Some(backing) = &argument.struct_backing_type {
            let writes = match backing {
                TAtomic::Scalar(TScalar::String(_)) => "a string",
                TAtomic::Scalar(TScalar::Bool(_)) => "a boolean",
                _ => "a number",
            };
            let argument = short(argument.original_name.as_bytes());
            context.collector.report_with_code(
                IssueCode::InvalidAttributeTarget,
                Issue::error(format!(
                    "`{written}` takes `{argument}`, which JSON writes as {writes}, and an MCP call sends an object. \
                     Take a struct with a `{argument}` field."
                ))
                .with_annotation(Annotation::primary(name_span).with_message("Declared here.")),
            );
        }

        return;
    }
    context.collector.report_with_code(
        IssueCode::InvalidAttributeTarget,
        Issue::error(format!(
            "`{}` is marked `[McpTool]`, and a tool takes one struct, which a `tools/call`'s arguments fill.",
            mago_bytes::BytesDisplay(method.original_name.as_bytes())
        ))
        .with_annotation(Annotation::primary(name_span).with_message("Declared here."))
        .with_help("Take the tool's arguments as the fields of one struct parameter."),
    );
}
