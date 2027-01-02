//! The calls of `Internal` that reach sharp/runtime's database driver, which the native `DriverConnection` makes.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

impl Front<'_, '_> {
    /// What a call of one of the database's natives gives, or none for any other native.
    pub(super) fn database_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let strings = Type::List(Element::Mixed);
        let (symbol, gives, parameters): (_, _, &[Type]) = match name {
            b"keepForGood" => ("sharp_app_keep_value", Type::Bool, &[Type::Object]),
            b"databasePool" => ("sharp_database_pool", Type::Int, &[Type::Text; 4]),
            b"databaseSetsUp" => ("sharp_database_sets_up", Type::Bool, &[Type::Int]),
            b"databaseQuery" => ("sharp_database_query", Type::Int, &[Type::Int, Type::Text, strings]),
            b"databaseSend" => ("sharp_database_send", Type::Int, &[Type::Int, Type::Text, strings]),
            b"databaseSent" => ("sharp_database_sent", Type::Bool, &[Type::Int]),
            b"databaseBatch" => ("sharp_database_batch", Type::Int, &[Type::Int, Type::Text]),
            b"databaseTake" => ("sharp_database_take", Type::Int, &[Type::Int]),
            b"databaseTaken" => ("sharp_database_taken", Type::Int, &[Type::Int]),
            b"databaseGiveBack" => ("sharp_database_give_back", Type::Bool, &[Type::Int]),
            b"databaseFresh" => ("sharp_database_fresh", Type::Int, &[Type::Int]),
            b"databaseSetUp" => ("sharp_database_set_up", Type::Bool, &[Type::Int, Type::Bool]),
            b"databaseClose" => ("sharp_database_close", Type::Bool, &[Type::Int]),
            b"databaseAwait" => ("sharp_database_over", Type::Bool, &[Type::Int]),
            b"databaseFailed" => ("sharp_database_failed", Type::Bool, &[Type::Int]),
            b"databaseFailure" => ("sharp_database_failure", strings, &[Type::Int]),
            b"databaseAffected" => ("sharp_database_affected", Type::Int, &[Type::Int]),
            b"databaseRows" => ("sharp_database_rows", Type::List(Element::Counted), &[Type::Int]),
            b"databaseAnswer" => ("sharp_database_answer", Type::Text, &[Type::Int]),
            b"databaseCount" => ("sharp_database_count", Type::Int, &[Type::Text]),
            b"databaseColumn" => ("sharp_database_column", Type::Mixed, &[Type::Text, Type::Int, Type::Int]),
            b"databaseFirst" => {
                ("sharp_database_first", Type::Table { text: true, values: Element::Mixed }, &[Type::Int])
            }
            b"databaseScalar" => ("sharp_database_scalar", Type::Mixed, &[Type::Int]),
            _ => return Ok(None),
        };
        if taken.len() != parameters.len() {
            return self.refuse(expression, "A database call with other arguments");
        }
        let mut values = Vec::with_capacity(taken.len());
        for (value, kind) in taken.iter().zip(parameters) {
            values.push(self.expression_as(body, value, Some(*kind))?);
        }
        if name != b"databaseAwait" {
            return Ok(Some(mir::Expression::Runtime(symbol, gives, values)));
        }
        let held = body.temporary(Type::Int);
        let Some(call) = values.pop() else {
            return self.refuse(expression, "A database call with other arguments");
        };
        let over = mir::Expression::Runtime(symbol, gives, vec![mir::Expression::Local(held)]);
        let turns = mir::Statement::Loop {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(over)),
            body: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
            step: Vec::new(),
            test_first: true,
        };

        Ok(Some(mir::Expression::Around(
            vec![mir::Statement::Set(held, call), turns],
            Box::new(mir::Expression::Bool(true)),
            Vec::new(),
        )))
    }
}
