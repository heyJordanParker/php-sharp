use mago_span::HasSpan;
use mago_syntax::cst::While;

use crate::analyzable::Analyzable;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::statement::r#loop;

impl<'ast, 'arena> Analyzable<'ast, 'arena> for While<'arena> {
    fn analyze<'ctx>(
        &'ast self,
        context: &mut Context<'ctx, 'arena>,
        block_context: &mut BlockContext<'ctx>,
        artifacts: &mut AnalysisArtifacts,
    ) -> Result<(), AnalysisError> {
        r#loop::analyze_for_or_while_loop(
            context,
            block_context,
            artifacts,
            &[],
            &[self.condition],
            &[],
            self.body.statements(),
            self.span(),
            self.label,
            r#loop::is_always_true(self.condition),
            "while",
        )?;

        context.report_non_bool_condition(self.condition, artifacts.get_expression_type(self.condition), "while");

        Ok(())
    }
}
