#![expect(clippy::module_inception)]

use std::fmt::Debug;

use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_span::Position;
use mago_span::Span;

pub use crate::cst::cst::*;
pub use crate::cst::node::*;
pub use crate::cst::sequence::Sequence;
pub use crate::cst::sequence::TokenSeparatedSequence;
pub use crate::cst::sequence::TokenSeparatedSequenceExt;
pub use crate::cst::trivia::Trivia;
pub use crate::cst::trivia::TriviaKind;
pub use crate::cst::trivia::TriviaSequenceExt;
use crate::dialect::Dialect;
use crate::error::ParseError;

pub mod cst;
pub mod node;
pub mod sequence;
pub mod trivia;

#[derive(Debug, Clone, Eq, PartialEq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Program<'arena> {
    pub file_id: FileId,
    #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Dialect::is_php"))]
    pub dialect: Dialect,
    pub source_text: &'arena [u8],
    pub trivia: Sequence<'arena, Trivia<'arena>>,
    pub statements: Sequence<'arena, Statement<'arena>>,
    pub errors: &'arena [ParseError<'arena>],
    /// The text of each law a class-like owes, as the parser read it at positions past `source_text`, with the position
    /// it starts at, as `rustc`'s source map holds the text of a macro's expansion.
    #[cfg_attr(feature = "serde", serde(skip))]
    pub owed_texts: &'arena [(u32, &'arena [u8])],
}

impl Program<'_> {
    /// The text `span` covers when it lies in the text of a law a class-like owes, which the parser read past the end of
    /// the source, or none when it lies in no such text.
    #[must_use]
    pub fn owed_text(&self, span: Span) -> Option<&[u8]> {
        self.owed_texts.iter().find_map(|(from, text)| {
            let start = span.start.offset.checked_sub(*from)? as usize;
            let end = span.end.offset.checked_sub(*from)? as usize;

            text.get(start..end)
        })
    }

    /// Whether the file's source writes what stands at `offset`: a law a class-like owes stands past it.
    #[must_use]
    pub fn writes(&self, offset: u32) -> bool {
        (offset as usize) < self.source_text.len()
    }

    /// Returns `true` if the program contains any parsing errors.
    #[inline]
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// Returns `true` if the program contains any non-inline script statements.
    #[must_use]
    pub fn has_script(&self) -> bool {
        for statement in &self.statements {
            if !matches!(statement, Statement::Inline(_)) {
                return true;
            }
        }

        false
    }
}

impl HasSpan for Program<'_> {
    fn span(&self) -> Span {
        let start = self.statements.first().map_or_else(Position::zero, |stmt| stmt.span().start);
        let end = self.statements.last().map_or_else(Position::zero, |stmt| stmt.span().end);

        Span::new(self.file_id, start, end)
    }
}
