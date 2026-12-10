use mago_hash::HashSet;

use mago_bytes::BytesDisplay;
use mago_span::HasSpan;
use mago_syntax::cst::ArrowFunction;
use mago_word::word;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::effects::check::report_escaping_functions;
use crate::error::AnalysisError;
use crate::statement::function_like::FunctionLikeBody;
use crate::statement::function_like::analyze_function_like;
use crate::statement::function_like::capture_lambda_locals;
use crate::statement::function_like::closure_parameter_types;
use crate::statement::function_like::merge_captured_references;
use crate::statement::function_like::receiver_class;
use crate::statement::function_like::report_untyped_lambda_parameters;
use crate::statement::function_like::report_value_for_void;
use crate::statement::function_like::resolve_closure_like_type;
use crate::statement::function_like::unused_parameter;
use crate::utils::expression::variable::get_variables_referenced_in_expression;
use crate::utils::missing_type_hints;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for ArrowFunction<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        let s = self.span();

        let Some(function_metadata) = context.codebase.get_closure_at(context.source_file, s) else {
            return Err(AnalysisError::InternalError(
                format!(
                    "Metadata for arrow function defined in `{}` at offset {} not found.",
                    BytesDisplay(&context.source_file.name),
                    s.start.offset
                ),
                s,
            ));
        };

        let mut scope = block_context.scope.lambda(function_metadata, self.r#static.is_some());
        if let Some(receiver) = &function_metadata.refined_this_type {
            scope.set_class_like(receiver_class(context, &receiver.type_union));
            scope.set_static(false);
        } else if let Some(bind_scope) = &artifacts.closure_bind_scope {
            if let Some(class_name) = bind_scope.class_name {
                scope.set_class_like(context.codebase.get_class_like(class_name));
            }
            scope.set_static(!bind_scope.has_this);
        }

        let mut inner_block_context = BlockContext::new(scope, context.settings.register_super_globals);

        let variables = if context.dialect.is_sharp() {
            capture_lambda_locals(context, s, block_context, &mut inner_block_context);

            HashSet::default()
        } else {
            get_variables_referenced_in_expression(self.expression, true)
        };
        let params = self.parameter_list.parameters.iter().map(|param| param.variable.name).collect::<HashSet<_>>();

        for (variable, _) in variables {
            if params.contains(&variable) {
                continue;
            }

            let variable_atom = word(variable);

            if inner_block_context.variables_possibly_in_scope.contains(&variable_atom) {
                continue;
            }

            block_context.add_conditionally_referenced_variable(variable);

            if let Some(existing_type) = block_context.locals.get(&variable_atom).cloned() {
                inner_block_context.locals.insert(variable_atom, existing_type);
            }

            inner_block_context.variables_possibly_in_scope.insert(variable_atom);
        }

        if !context.settings.allow_implicit_pipe_callable_types || !block_context.flags.inside_pipe_callable() {
            for parameter in &self.parameter_list.parameters {
                missing_type_hints::check_parameter_type_hint(
                    context,
                    block_context.scope.get_class_like(),
                    function_metadata,
                    parameter,
                );
            }

            missing_type_hints::check_return_type_hint(
                context,
                block_context.scope.get_class_like(),
                function_metadata,
                b"arrow function",
                self.return_type_hint.as_ref(),
                self.span(),
            );
        }

        // Check for imprecise type hints (bare `array` or `iterable`)
        for (i, parameter) in self.parameter_list.parameters.iter().enumerate() {
            missing_type_hints::check_imprecise_parameter_type_hint(context, function_metadata, parameter, i);
        }

        missing_type_hints::check_imprecise_return_type_hint(
            context,
            function_metadata,
            b"arrow function",
            self.return_type_hint.as_ref(),
        );

        let inferred_parameter_types =
            artifacts.get_expected_type(self).map(|expected| closure_parameter_types(context, expected));
        report_untyped_lambda_parameters(context, &self.parameter_list, inferred_parameter_types.as_ref());
        if let Some(expected) = artifacts.get_expected_type(self) {
            report_value_for_void(context, expected, self.expression);
        }
        let inner_artifacts = analyze_function_like(
            context,
            artifacts,
            &mut inner_block_context,
            function_metadata,
            &self.parameter_list,
            None,
            FunctionLikeBody::Expression(self.expression),
            inferred_parameter_types.clone(),
        )?;
        if context.dialect.is_sharp() {
            report_escaping_functions(
                context,
                artifacts,
                function_metadata,
                &self.parameter_list,
                FunctionLikeBody::Expression(self.expression),
            );
        }

        let has_returned = inner_block_context.flags.has_returned();
        merge_captured_references(context, block_context, inner_block_context);

        let resulting_closure = resolve_closure_like_type(
            context,
            s,
            function_metadata,
            has_returned,
            inner_artifacts,
            inferred_parameter_types.as_ref(),
        );

        artifacts.set_expression_type(self, resulting_closure);

        if context.settings.find_unused_parameters {
            unused_parameter::check_unused_params(
                function_metadata,
                self.parameter_list.parameters.as_slice(),
                FunctionLikeBody::Expression(self.expression),
                context,
            );
        }

        Ok(())
    }
}
