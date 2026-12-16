use crate::T;
use crate::cst::cst::Emit;
use crate::error::ParseError;
use crate::parser::Parser;

impl<'arena> Parser<'_, 'arena> {
    /// Whether a PHP# `emit` statement starts here. Spec section 2 reserves `emit`, so in a `.sharp` file it always
    /// starts one at the start of a statement, as in `await emit new OrderPaid(…);`, `emit new OrderPaid(…);` and
    /// `emit(paid);`. Plain PHP keeps `emit` a name.
    pub(crate) fn is_at_emit(&mut self) -> Result<bool, ParseError<'arena>> {
        if !self.dialect.is_sharp() {
            return Ok(false);
        }
        let is = |token: Option<crate::token::Token<'_>>, word: &[u8]| {
            token.is_some_and(|token| token.kind == T![Identifier] && token.value == word)
        };
        let first = self.stream.lookahead(0)?;
        if is(first, b"emit") {
            return Ok(true);
        }

        Ok(is(first, b"await") && is(self.stream.lookahead(1)?, b"emit"))
    }

    /// Parses a PHP# `emit` statement, spec section 15: `await` when it waits for the listeners, `emit`, the event it
    /// raises, and its terminator.
    pub(crate) fn parse_emit(&mut self) -> Result<Emit<'arena>, ParseError<'arena>> {
        let awaits = self.stream.lookahead(0)?.is_some_and(|token| token.value == b"await");

        Ok(Emit {
            r#await: if awaits { Some(self.expect_any_keyword()?) } else { None },
            emit: self.expect_any_keyword()?,
            value: self.parse_expression()?,
            terminator: self.parse_terminator()?,
        })
    }
}
