use std::rc::Rc;

use mago_codex::assertion::Assertion;
use mago_codex::ttype::add_optional_union_type;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::expander::StaticClassType;
use mago_codex::ttype::expander::TypeExpansionOptions;
use mago_codex::ttype::expander::expand_union;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::get_never;
use mago_codex::ttype::get_null;
use mago_codex::ttype::union::TUnion;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::NullSafePropertyAccess;
use mago_syntax::cst::PropertyAccess;
use mago_word::Word;
use mago_word::concat_word;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::expression::access::explain_unnarrowed_property;
use crate::expression::access::reads_declared_type;
use crate::expression::access::refuse_static_through_class_value;
use crate::expression::call::analyze_extension_access;
use crate::expression::call::method_call::with_receiver_type;
use crate::expression::is_refused_type;
use crate::resolver::property::resolve_instance_properties;
use crate::utils::expression::get_block_expression_id;
use crate::utils::expression::get_property_access_expression_id;
use crate::utils::expression::is_this;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for PropertyAccess<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        analyze_property_access(
            context,
            block_context,
            artifacts,
            self.span(),
            self.object,
            self.arrow.span(),
            &self.property,
            false,
        )
    }
}

impl<'ast, 'arena> Analyzable<'ast, 'arena> for NullSafePropertyAccess<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        analyze_property_access(
            context,
            block_context,
            artifacts,
            self.span(),
            self.object,
            self.question_mark_arrow.span(),
            &self.property,
            true,
        )
    }
}

#[inline]
fn analyze_property_access<'ctx, 'ast, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    span: Span,
    object: &'ast Expression<'arena>,
    arrow_span: Span,
    property_selector: &'ast ClassLikeMemberSelector<'arena>,
    is_null_safe: bool,
) -> Result<(), AnalysisError> {
    let property_access_id = get_property_access_expression_id(
        object,
        property_selector,
        is_null_safe,
        block_context.scope.get_class_like_name(),
        context.resolved_names,
        Some(context.codebase),
    );
    let name = match property_selector {
        ClassLikeMemberSelector::Identifier(name) => Some(concat_word!("$", name.value)),
        _ => None,
    };
    let reads_declared_type = reads_declared_type(context, block_context, object, name);

    // A read the code takes as a function may be a method's value, spec section 14.3, so it is resolved again, as is a
    // read that takes its declared type.
    if context.settings.memoize_properties
        && !reads_declared_type
        && !artifacts.get_expected_type(&span).is_some_and(|expected| expected.to_non_nullable().is_callable())
        && let Some(property_access_id) = &property_access_id
        && let Some(existing_type) = block_context.locals.get(property_access_id).cloned()
    {
        // The receiver still gets its type, which the PHP# lowering reads and the reference below looks up.
        object.analyze(context, block_context, artifacts)?;
        add_memoized_property_reference(context, block_context, artifacts, object, property_selector)?;

        artifacts.set_rc_expression_type(&span, existing_type);

        return Ok(());
    }

    let resolution_result = resolve_instance_properties(
        context,
        block_context,
        artifacts,
        object,
        property_selector,
        arrow_span,
        is_null_safe,
        None,
    )?;
    // The receiver's parts that declare no member of the name read the extension's computed property, spec section 26,
    // whose type joins the other parts' below.
    let extension_type = match resolution_result.part_extension.clone() {
        Some((extension, rest)) => {
            with_receiver_type(artifacts, object, rest, |artifacts| {
                analyze_extension_access(
                    context,
                    block_context,
                    artifacts,
                    extension,
                    object,
                    None,
                    None,
                    is_null_safe,
                    span,
                )
            })?;

            artifacts.get_expression_type(&span).cloned()
        }
        None => None,
    };
    // A read the analysis records what it runs for, a method value the lowering writes from that, spec section 14.3, or
    // an extension's, is resolved again at each read, so no later read takes its type from this one.
    let property_access_id = property_access_id.filter(|_| artifacts.get_callees(&span).next().is_none());

    if let Some(extension) = resolution_result.extension {
        return analyze_extension_access(
            context,
            block_context,
            artifacts,
            extension,
            object,
            None,
            None,
            is_null_safe,
            span,
        );
    }

    // A class value reflects, and reads no static, spec section 25.
    if resolution_result.class_value
        && let ClassLikeMemberSelector::Identifier(name) = property_selector
    {
        refuse_static_through_class_value(context, artifacts, object, name, "read", span);

        return Ok(());
    }

    let mut resulting_expression_type = None;
    if !resolution_result.has_error_path {
        for resolved_property in resolution_result.properties {
            resulting_expression_type = Some(add_optional_union_type(
                resolved_property.property_type,
                resulting_expression_type.as_ref(),
                context.codebase,
            ));
        }

        if resolution_result.has_ambiguous_path
            || resolution_result.encountered_mixed
            || resolution_result.has_possibly_defined_property
        {
            resulting_expression_type =
                Some(add_optional_union_type(get_mixed(), resulting_expression_type.as_ref(), context.codebase));
        }

        // A PHP# read of a value with no properties at all was refused, so it reports nothing again. PHP reads `null`.
        if resolution_result.has_invalid_path && resulting_expression_type.is_none() && context.dialect.is_sharp() {
            resulting_expression_type = Some(TUnion::from_atomic(TAtomic::Error));
        } else if resolution_result.has_invalid_path || resolution_result.encountered_null {
            // The `null` stands beside the properties' types, which keep their parts, so `maybe?.rows` on a property
            // that may hold a `List<int>` or a `List<string>` keeps both, as `box.rows` does, spec section 14.4.
            resulting_expression_type = Some(resulting_expression_type.map_or_else(get_null, TUnion::as_nullable));
        }
    }

    let narrowed_from_non_nullsafe = if is_null_safe
        && !reads_declared_type
        && let Some(object_type) = artifacts.get_rc_expression_type(object)
        && !object_type.can_be_null()
        && !object_type.possibly_undefined()
        && let Some(non_nullsafe_id) = get_property_access_expression_id(
            object,
            property_selector,
            false,
            block_context.scope.get_class_like_name(),
            context.resolved_names,
            Some(context.codebase),
        ) {
        block_context.locals.get(&non_nullsafe_id).cloned()
    } else {
        None
    };

    if is_null_safe && let Some(var_id) = get_block_expression_id(object, context, block_context) {
        artifacts
            .true_branch_only_assertions
            .entry((span.start.offset, span.end.offset))
            .or_default()
            .entry(var_id)
            .or_default()
            .push(vec![Assertion::IsNotType(TAtomic::Null)]);
    }

    if let Some(narrowed_rc) = narrowed_from_non_nullsafe {
        if let Some(property_access_id) = property_access_id {
            block_context.locals.insert(property_access_id, Rc::clone(&narrowed_rc));
        }

        artifacts.set_rc_expression_type(&span, narrowed_rc);
        return Ok(());
    }

    let refused_object =
        artifacts.get_expression_type(object).filter(|object_type| is_refused_type(object_type)).cloned();
    // A read through a refused `this`, as in a static method, still names its class's property.
    if refused_object.is_some() {
        add_memoized_property_reference(context, block_context, artifacts, object, property_selector)?;
    }
    // A PHP# read the resolution refused reported itself, so what it gives reports nothing again.
    let mut resulting_type = refused_object.or(resulting_expression_type).unwrap_or_else(|| {
        if context.dialect.is_sharp() && resolution_result.has_error_path {
            TUnion::from_atomic(TAtomic::Error)
        } else {
            get_never()
        }
    });
    let object_has_nullsafe_null = artifacts.get_expression_type(object).is_some_and(|t| t.has_nullsafe_null());
    if resolution_result.all_properties_non_nullable
        && ((is_null_safe && resolution_result.encountered_null) || object_has_nullsafe_null)
    {
        resulting_type.set_nullsafe_null(true);
    }
    if let Some(extension_type) = extension_type {
        resulting_type = add_optional_union_type(extension_type, Some(&resulting_type), context.codebase);
    }

    expand_union(
        context.codebase,
        &mut resulting_type,
        &TypeExpansionOptions {
            self_class: block_context.scope.get_class_like_name(),
            static_class_type: if let Some(calling_class) = block_context.scope.get_class_like_name() {
                StaticClassType::Name(calling_class)
            } else {
                StaticClassType::None
            },
            ..Default::default()
        },
    );

    let resulting_type = Rc::new(resulting_type);
    if let Some(property_access_id) = property_access_id {
        if reads_declared_type {
            explain_unnarrowed_property(context, block_context, property_access_id, span, &resulting_type);
        }
        block_context.locals.insert(property_access_id, Rc::clone(&resulting_type));
    }

    artifacts.set_rc_expression_type(&span, resulting_type);

    Ok(())
}

/// Adds symbol reference for a memoized property access, or one through a refused receiver.
///
/// When property access is memoized or its receiver refused, we still need to track the symbol reference
/// so that unused property detection works correctly.
fn add_memoized_property_reference<'ctx, 'ast, 'arena>(
    context: &Context<'ctx, 'arena>,
    block_context: &BlockContext<'ctx>,
    artifacts: &mut AnalysisArtifacts,
    object: &'ast Expression<'arena>,
    property_selector: &'ast ClassLikeMemberSelector<'arena>,
) -> Result<(), AnalysisError> {
    let property_name = match property_selector {
        ClassLikeMemberSelector::Identifier(ident) => concat_word!(b"$", ident.value),
        _ => return Ok(()),
    };

    let mut declaring_classes: Vec<Word> = Vec::new();

    if is_this(object, context.resolved_names) {
        if let Some(class_name) = block_context.scope.get_class_like_name()
            && let Some(declaring_class) = context.codebase.get_declaring_property_class(class_name, property_name)
        {
            declaring_classes.push(declaring_class);
        }
    } else if let Some(object_type) = artifacts.get_rc_expression_type(object) {
        for atomic in object_type.types.iter() {
            for class_name in atomic.get_all_object_names() {
                if let Some(declaring_class) = context.codebase.get_declaring_property_class(class_name, property_name)
                {
                    declaring_classes.push(declaring_class);
                }
            }
        }
    }

    // Add references (after releasing the immutable borrow)
    for declaring_class in declaring_classes {
        artifacts.symbol_references.add_reference_for_property_read(
            context.codebase,
            &block_context.scope,
            declaring_class,
            property_name,
        );
    }

    Ok(())
}
