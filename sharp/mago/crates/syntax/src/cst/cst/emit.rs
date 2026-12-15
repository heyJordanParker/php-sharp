use mago_span::HasSpan;
use mago_span::Span;

use crate::cst::cst::expression::Expression;
use crate::cst::cst::keyword::Keyword;
use crate::cst::cst::terminator::Terminator;

/// Represents a PHP# `emit` statement, spec section 15: it raises the event its expression gives, and with `await` it
/// waits for the event's listeners, which `emit` alone never runs.
///
/// Example:
///
/// ```csharp
/// await emit new OrderPaid(order.id, order.total);
/// ```
#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Emit<'arena> {
    pub r#await: Option<Keyword<'arena>>,
    pub emit: Keyword<'arena>,
    pub value: &'arena Expression<'arena>,
    pub terminator: Terminator<'arena>,
}

impl HasSpan for Emit<'_> {
    fn span(&self) -> Span {
        self.r#await.as_ref().map_or(self.emit.span(), Keyword::span).join(self.terminator.span())
    }
}
