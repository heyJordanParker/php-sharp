use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::expander::get_parameter_dependent_signature_of_function_like_identifier;
use mago_codex::ttype::expander::get_signature_of_function_like_identifier;
use mago_codex::ttype::get_mixed_closure;
use mago_codex::ttype::get_never;
use mago_codex::ttype::template::TemplateResult;
use mago_codex::ttype::union::TUnion;
use mago_span::HasSpan;
use mago_syntax::cst::MethodPartialApplication;
use mago_word::WordMap;

use super::record_passed;
use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::expression::partial_application::create_closure_from_first_class_callable;
use crate::expression::partial_application::create_closure_from_partial_application;
use crate::invocation::Invocation;
use crate::invocation::InvocationArgumentsSource;
use crate::invocation::InvocationTarget;
use crate::invocation::InvocationTargetParameter;
use crate::invocation::MethodInvocationKind;
use crate::invocation::MethodTargetContext;
use crate::invocation::analyzer::analyze_invocation;
use crate::invocation::template_result::populate_template_result_from_invocation;
use crate::resolver::method::resolve_method_targets;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for MethodPartialApplication<'arena> {
    #[allow(clippy::expect_used)]
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        let method_resolution =
            resolve_method_targets(context, block_context, artifacts, self.object, &self.method, false, self.span())?;

        for resolved_method in &method_resolution.resolved_methods {
            artifacts.symbol_references.add_reference_for_method_call(
                context.codebase,
                &block_context.scope,
                &resolved_method.method_identifier,
            );
            let (class, method) = resolved_method.method_identifier.get_key();
            record_passed(context, artifacts, self.span(), FunctionLikeIdentifier::Method(class, method));
        }

        let resulting_type = if self.argument_list.is_first_class_callable() {
            let mut closure_types = Vec::new();
            for resolved_method in method_resolution.resolved_methods {
                let identifier = FunctionLikeIdentifier::Method(
                    resolved_method.method_identifier.get_class_name(),
                    resolved_method.method_identifier.get_method_name(),
                );

                let Some(signature) = get_signature_of_function_like_identifier(&identifier, context.codebase) else {
                    continue;
                };

                let Some(method_metadata) = context.codebase.get_function_like(&identifier) else {
                    continue;
                };

                let class_metadata = context
                    .codebase
                    .get_class_like(resolved_method.classname)
                    .expect("class-like metadata should exist for resolved method");

                let invocation_target = InvocationTarget::FunctionLike {
                    identifier,
                    metadata: method_metadata,
                    inferred_return_type: None,
                    effective_signature: None,
                    method_context: Some(MethodTargetContext {
                        invocation_kind: MethodInvocationKind::Instance,
                        declaring_method_id: Some(resolved_method.method_identifier),
                        class_like_metadata: class_metadata,
                        class_type: resolved_method.static_class_type,
                        declaring_object_type: resolved_method.declaring_object,
                    }),
                    span: self.method.span(),
                };

                let invocation = Invocation::new(
                    invocation_target,
                    InvocationArgumentsSource::PartialArgumentList(&self.argument_list),
                    self.span(),
                );
                let mut template_result = TemplateResult::default();
                populate_template_result_from_invocation(context, &invocation, &mut template_result);

                closure_types.push(create_closure_from_first_class_callable(context, signature, &template_result));
            }

            if closure_types.is_empty() {
                if method_resolution.has_invalid_target { get_never() } else { get_mixed_closure() }
            } else {
                TUnion::from_vec(closure_types)
            }
        } else {
            let mut closure_types = Vec::new();
            for resolved_method in method_resolution.resolved_methods {
                let identifier = FunctionLikeIdentifier::Method(
                    resolved_method.method_identifier.get_class_name(),
                    resolved_method.method_identifier.get_method_name(),
                );

                let Some(signature) =
                    get_parameter_dependent_signature_of_function_like_identifier(&identifier, context.codebase)
                else {
                    continue;
                };

                let Some(method_metadata) = context.codebase.get_function_like(&identifier) else {
                    continue;
                };

                let class_metadata = context
                    .codebase
                    .get_class_like(resolved_method.classname)
                    .expect("class-like metadata should exist for resolved method");

                let method_target_context = MethodTargetContext {
                    invocation_kind: MethodInvocationKind::Instance,
                    declaring_method_id: Some(resolved_method.method_identifier),
                    class_like_metadata: class_metadata,
                    class_type: resolved_method.static_class_type,
                    declaring_object_type: resolved_method.declaring_object,
                };

                let original_parameters: Vec<_> =
                    method_metadata.parameters.iter().map(InvocationTargetParameter::FunctionLike).collect();

                let invocation_target = InvocationTarget::FunctionLike {
                    identifier,
                    metadata: method_metadata,
                    inferred_return_type: None,
                    effective_signature: None,
                    method_context: Some(method_target_context),
                    span: self.method.span(),
                };

                let mut invocation = Invocation::new(
                    invocation_target,
                    InvocationArgumentsSource::PartialArgumentList(&self.argument_list),
                    self.span(),
                );

                let mut template_result = TemplateResult::default();
                let mut parameter_types = WordMap::default();

                analyze_invocation(
                    context,
                    block_context,
                    artifacts,
                    &mut invocation,
                    Some((resolved_method.classname, None)),
                    None,
                    &mut template_result,
                    &mut parameter_types,
                )?;

                closure_types.push(create_closure_from_partial_application(
                    context,
                    &invocation,
                    &signature,
                    &self.argument_list,
                    &original_parameters,
                    &template_result,
                    &parameter_types,
                ));
            }

            if closure_types.is_empty() {
                if method_resolution.has_invalid_target { get_never() } else { get_mixed_closure() }
            } else {
                TUnion::from_vec(closure_types)
            }
        };

        artifacts.set_expression_type(self, resulting_type);

        Ok(())
    }
}
