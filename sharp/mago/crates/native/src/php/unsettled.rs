//! A variable that may hold nothing where it is read. Its local holds the marker of nothing written, which is null, and
//! a read that is not quiet warns as PHP does.

use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::boxed;
use super::unset::unwritten;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

const MAY_NOT_BE_SET: &str = "A variable that may not be set";

impl Front<'_> {
    /// Whether the function holds the variable as one that may hold nothing.
    pub(super) fn is_unsettled(&self, name: &[u8]) -> bool {
        self.unsettled.iter().any(|held| held == name)
    }

    /// Whether a write names a variable of the function's own that may hold nothing where it is written.
    pub(super) fn written_unset(&self, body: &Body, name: &[u8]) -> bool {
        name != b"$GLOBALS"
            && !body.set.contains(name)
            && !body.globals.contains(name)
            && !body.shared.contains_key(name)
    }

    /// Holds the variable as one that may hold nothing, which has its function written again.
    pub(super) fn unsettle<T>(&mut self, node: &impl HasSpan, name: &[u8]) -> Result<T, Unsupported> {
        if !self.is_unsettled(name) {
            self.unsettled.push(name.to_vec());
            // A parameter that `unset` empties takes a local of any type.
            self.widened.insert(name.to_vec());
        }

        self.refuse(node, MAY_NOT_BE_SET)
    }

    /// Starts each variable that may hold nothing, and that no parameter gives a value, with nothing.
    pub(super) fn declare_unsettled(&self, body: &mut Body, statements: &mut Vec<mir::Statement>) {
        for name in &self.unsettled {
            if body.names.contains_key(name) {
                continue;
            }
            let local = body.temporary((Type::Mixed, None));
            statements.push(mir::Statement::Set(local, unwritten()));
            body.names.insert(name.clone(), local);
            body.set.insert(name.clone());
        }
    }

    /// `unset` of a variable: one held by reference lets go of the shared value and takes one of its own, and any
    /// other comes to hold nothing.
    pub(super) fn variable_unset(
        &mut self,
        body: &Body,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let Expression::Variable(Variable::Direct(variable)) = value else {
            return self.refuse(value, "This statement");
        };
        if let Some(&holder) = body.shared.get(variable.name) {
            let null = vec![mir::Expression::Null(Type::Mixed)];
            let own = mir::Expression::Runtime("sharp_shared_new", Type::Object, null);

            return Ok(mir::Statement::Set(holder, own));
        }
        match body.names.get(variable.name) {
            Some(&local) if self.is_unsettled(variable.name) => Ok(mir::Statement::Set(local, unwritten())),
            _ => self.unsettle(value, variable.name),
        }
    }

    /// The read of the variable's local, which warns where nothing is written to it.
    pub(super) fn unsettled_read(&mut self, node: &impl HasSpan, name: &[u8], local: mir::Local) -> mir::Expression {
        let shown = name.strip_prefix(b"$").unwrap_or(name).to_vec();
        let passed = vec![
            mir::Expression::Local(local),
            mir::Expression::Text(shown),
            mir::Expression::Text(self.file.as_bytes().to_vec()),
            boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(node)))),
        ];
        self.raises = true;

        mir::Expression::Runtime("sharp_variable", Type::Mixed, passed)
    }
}
