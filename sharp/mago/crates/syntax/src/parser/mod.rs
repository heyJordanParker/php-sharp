use mago_allocator::prelude::*;

use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::HasFileId;
use mago_span::HasSpan;
use mago_span::Position;
use mago_span::Span;
use mago_syntax_core::input::Input;

use crate::cst::Expression;
use crate::cst::Hint;
use crate::cst::Namespace;
use crate::cst::NamespaceBody;
use crate::cst::Program;
use crate::cst::Statement;
use crate::cst::sequence::Sequence;
use crate::dialect::Dialect;
use crate::error::ParseError;
use crate::lexer::Lexer;
use crate::parser::stream::TokenStream;
use crate::settings::ParserSettings;
use crate::walker::MutWalker;

mod internal;

pub mod stream;

/// Maximum recursion depth of statement and expression parsing, which bounds the parser's work on deeply nested input.
///
/// A PHP# file nests no statement or expression deeper, however the parser built it, so the engine compiles every
/// PHP# file the parser accepts.
pub(crate) const MAX_RECURSION_DEPTH: u16 = 512;

/// The names of the laws a class-like owes, spec section 19, which the parser adds when it declares `operator ==`.
pub const OWED_LAW_NAMES: [&str; 5] = [
    "equalityIsReflexive",
    "equalityIsSymmetric",
    "equalityIsTransitive",
    "hashFollowsEquality",
    "orderingFollowsEquality",
];

#[derive(Debug, Default)]
pub struct State<'arena> {
    pub within_string_interpolation: bool,
    /// Whether the parser is inside a `{ … }` block of statements, where a PHP# statement never starts with an
    /// attribute list.
    pub within_block: bool,
    pub recursion_depth: u16,
    /// The second `>` of a `>>` that closed two PHP# type argument lists at once, as in `Map<int, List<int>>`, which
    /// the outer list takes as its own `>`.
    pub closing_angle: Option<Span>,
    /// The class-like whose members the parser reads, as a message names it: `A class`, `An interface`, `An enum`,
    /// `A trait` or `A module`.
    pub members_of: &'static str,
    /// The name of the class-like whose members the parser reads, which its constructor writes, or `None` for an
    /// anonymous class, a module and an extension.
    pub members_name: Option<&'arena [u8]>,
    /// Whether the class whose members the parser reads has a parent or an interface, which may declare the `hash()` it lacks.
    pub extends_a_class: bool,
    /// The type parameter names of the class whose members the parser reads, as `T` or `TKey, TValue`, or `None` when
    /// it declares none.
    pub type_parameters_of: Option<&'arena str>,
    /// The first position past the file's source no node holds, where the next law a class-like owes is read from, so
    /// that no two nodes share a position.
    pub owed_end: u32,
    /// The text of each law a class-like owes, with the position it was read at.
    pub owed_texts: std::vec::Vec<(u32, &'arena [u8])>,
}

/// The main parser for PHP source code.
///
/// The parser holds an arena reference, the token stream, and parsing state.
#[allow(clippy::field_scoped_visibility_modifiers)]
pub struct Parser<'input, 'arena>
where
    'input: 'arena,
{
    pub(crate) arena: &'arena LocalArena,
    pub(crate) dialect: Dialect,
    /// The source text, which a form outside the PHP# grammar is read from to fail as a typo does.
    pub(crate) source: &'input [u8],
    pub(crate) state: State<'arena>,
    pub(crate) stream: TokenStream<'input, 'arena>,
    pub(crate) errors: Vec<'arena, ParseError<'arena>, LocalArena>,
}

impl<'input, 'arena> Parser<'input, 'arena> {
    /// Creates a new parser for the given PHP content.
    ///
    /// # Parameters
    ///
    /// - `arena`: The memory arena for allocations.
    /// - `file_id`: The ID of the file being parsed.
    /// - `content`: The content to parse.
    /// - `settings`: The parser settings.
    ///
    /// # Returns
    ///
    /// A new `Parser` instance.
    #[inline]
    pub fn new(arena: &'arena LocalArena, file_id: FileId, content: &'input [u8], settings: ParserSettings) -> Self {
        Self::for_dialect(arena, file_id, content, Dialect::Php, settings)
    }

    fn for_dialect(
        arena: &'arena LocalArena,
        file_id: FileId,
        content: &'input [u8],
        dialect: Dialect,
        settings: ParserSettings,
    ) -> Self {
        let input = Input::new(file_id, content);
        let lexer = match dialect {
            Dialect::Php => Lexer::new(input, settings.lexer),
            Dialect::Sharp => Lexer::sharp(input, settings.lexer),
        };
        let stream = TokenStream::new(arena, lexer);

        Self { arena, dialect, source: content, state: State::default(), stream, errors: Vec::new_in(arena) }
    }

    /// A parser of `content`, PHP# text the file does not hold, whose first byte sits at `anchor`.
    pub(crate) fn anchored(&self, content: &'arena [u8], anchor: Position) -> Parser<'arena, 'arena> {
        let input = Input::anchored_at(self.stream.file_id(), content, anchor);
        let stream = TokenStream::new(self.arena, Lexer::sharp(input, ParserSettings::default().lexer));
        let state = State {
            members_of: self.state.members_of,
            members_name: self.state.members_name,
            extends_a_class: self.state.extends_a_class,
            type_parameters_of: self.state.type_parameters_of,
            ..State::default()
        };

        Parser {
            arena: self.arena,
            dialect: Dialect::Sharp,
            source: content,
            state,
            stream,
            errors: Vec::new_in(self.arena),
        }
    }

    /// Creates a new parser for the given file, in the dialect its name selects.
    ///
    /// # Parameters
    ///
    /// - `arena`: The memory arena for allocations.
    /// - `file`: The file to parse.
    /// - `settings`: The parser settings.
    ///
    /// # Returns
    ///
    /// A new `Parser` instance.
    pub fn for_file(arena: &'arena LocalArena, file: &'input File, settings: ParserSettings) -> Self {
        let mut parser = Self::for_dialect(arena, file.file_id(), file.sharp_source(), Dialect::of(file), settings);
        parser.report_lowering_errors(file);

        parser
    }

    /// Reports the mistakes the lowering of a `.sharphtml` file found, which a file of any other name has none of.
    fn report_lowering_errors(&mut self, file: &File) {
        for error in file.lowering_errors() {
            let message = self.arena.alloc_slice_copy(error.message.as_bytes());
            let span = Span::new(file.file_id(), Position::new(error.start), Position::new(error.end));
            self.errors.push(ParseError::MarkupInSharp(message, span));
        }
    }

    /// Parses and returns the program CST.
    fn parse(mut self, source_text: &'arena [u8], file_id: FileId) -> &'arena Program<'arena> {
        let mut statements = Vec::new_in(self.arena);
        // Whether the loop is skipping the tokens after an error, which report nothing until a statement parses again.
        // PHP# recovers so, as TypeScript's parser does, and PHP keeps upstream's error per skipped token.
        let mut recovering = false;

        loop {
            let reached_eof = match self.stream.has_reached_eof() {
                Ok(eof) => eof,
                Err(err) => {
                    self.errors.push(ParseError::from(err));
                    break;
                }
            };

            if reached_eof {
                break;
            }

            // Record position before parsing to detect infinite loops
            let position_before = self.stream.current_position();
            let errors_before = self.errors.len();

            match self.parse_statement() {
                Ok(statement) => {
                    if self.accepts_nesting(&statement, 0, errors_before) {
                        statements.push(statement);
                    }
                    recovering = false;
                }
                Err(_) if recovering => self.errors.truncate(errors_before),
                Err(err) => {
                    self.errors.push(err);
                    self.accepts_nesting_errors(errors_before);
                    recovering = self.dialect.is_sharp();
                }
            }

            // Safety check: if we didn't advance at all, skip a token to prevent infinite loop.
            // This can happen with orphan keywords like `finally`, `catch`, `else`, etc.
            // that are preserved by the expression parser but not handled by the statement parser.
            let position_after = self.stream.current_position();
            if position_after == position_before
                && let Ok(Some(token)) = self.stream.lookahead(0)
            {
                if !recovering {
                    self.errors.push(self.stream.unexpected(Some(token), &[]));
                    recovering = self.dialect.is_sharp();
                }
                let _ = self.stream.consume();
            }
        }

        // A PHP# parse error where the one before it starts says nothing new, as TypeScript's parser reports one error
        // per position.
        if self.dialect.is_sharp() {
            let mut last = None;
            self.errors.retain(|error| last.replace(error.span().start) != Some(error.span().start));
        }

        self.arena.alloc(Program {
            file_id,
            dialect: self.dialect,
            source_text,
            statements: Sequence::new(statements),
            trivia: self.stream.get_trivia(),
            errors: self.errors.leak(),
            owed_texts: self.arena.alloc_slice_copy(&self.state.owed_texts),
        })
    }

    /// The error for a statement or expression that recursed past [`MAX_RECURSION_DEPTH`] while parsing.
    pub(crate) fn recursion_limit_exceeded(&self, span: Span) -> ParseError<'arena> {
        match self.dialect {
            Dialect::Php => ParseError::RecursionLimitExceeded(span),
            Dialect::Sharp => ParseError::NestingTooDeepInSharp(span),
        }
    }

    /// Whether a PHP# statement parsed `depth` levels deep, whose parse added the errors from `errors_before` on, nests
    /// its statements, expressions and types at most [`MAX_RECURSION_DEPTH`] levels deep. The parser builds a chain
    /// such as `a + b + c` or `a.f().g()` in a loop, so only the finished statement shows how deep the chain nests.
    /// The parser leaves out a statement it refuses, with one error, so no later pass walks a tree deeper than the
    /// engine compiles. A namespace without braces checks each of its statements as it parses them.
    fn accepts_nesting(&mut self, statement: &Statement<'arena>, depth: usize, errors_before: usize) -> bool {
        if self.dialect == Dialect::Php
            || matches!(statement, Statement::Namespace(Namespace { body: NamespaceBody::Implicit(_), .. }))
        {
            return true;
        }

        if !self.accepts_nesting_errors(errors_before) {
            return false;
        }

        let mut nesting = Nesting { depth, too_deep: None };
        nesting.walk_statement(statement, &mut ());
        match nesting.too_deep {
            Some(span) => {
                self.errors.push(ParseError::NestingTooDeepInSharp(span));

                false
            }
            None => true,
        }
    }

    /// Keeps the first PHP# nesting error among the errors from `errors_before` on, which parsing one statement
    /// added. Each recursion past [`MAX_RECURSION_DEPTH`] reports one, and the parser recovers and recurses again, so
    /// one deep chain would report one for every 512 levels. Returns whether the statement had none.
    fn accepts_nesting_errors(&mut self, errors_before: usize) -> bool {
        let mut first = true;
        let mut index = errors_before;
        while index < self.errors.len() {
            if matches!(self.errors[index], ParseError::NestingTooDeepInSharp(_)) {
                if first {
                    first = false;
                } else {
                    self.errors.remove(index);
                    continue;
                }
            }

            index += 1;
        }

        first
    }
}

/// Finds a statement, expression or type nested deeper than [`MAX_RECURSION_DEPTH`], counting the statements,
/// expressions and types around it. It records the first one it leaves past the limit, which has nothing nested
/// deeper, so its span takes no recursion to compute.
struct Nesting {
    depth: usize,
    too_deep: Option<Span>,
}

impl Nesting {
    fn leave(&mut self, node: &impl HasSpan) {
        if self.depth > usize::from(MAX_RECURSION_DEPTH) && self.too_deep.is_none() {
            self.too_deep = Some(node.span());
        }

        self.depth -= 1;
    }
}

impl<'ast, 'arena> MutWalker<'ast, 'arena, ()> for Nesting {
    fn walk_in_statement(&mut self, _: &'ast Statement<'arena>, _: &mut ()) {
        self.depth += 1;
    }

    fn walk_out_statement(&mut self, statement: &'ast Statement<'arena>, _: &mut ()) {
        self.leave(statement);
    }

    fn walk_in_expression(&mut self, _: &'ast Expression<'arena>, _: &mut ()) {
        self.depth += 1;
    }

    fn walk_out_expression(&mut self, expression: &'ast Expression<'arena>, _: &mut ()) {
        self.leave(expression);
    }

    fn walk_in_hint(&mut self, _: &'ast Hint<'arena>, _: &mut ()) {
        self.depth += 1;
    }

    fn walk_out_hint(&mut self, hint: &'ast Hint<'arena>, _: &mut ()) {
        self.leave(hint);
    }
}

/// Parses the given file in the dialect its name selects and returns the program CST.
///
/// # Parameters
///
/// - `arena`: The memory arena for allocations.
/// - `file`: The file to parse.
///
/// # Returns
///
/// The parsed `Program` CST.
#[inline]
pub fn parse_file<'arena>(arena: &'arena LocalArena, file: &File) -> &'arena Program<'arena> {
    parse_file_with_settings(arena, file, ParserSettings::default())
}

/// Parses the given file with custom settings, in the dialect its name selects, and returns the program CST.
///
/// # Parameters
///
/// - `arena`: The memory arena for allocations.
/// - `file`: The file to parse.
/// - `settings`: The parser settings.
///
/// # Returns
///
/// The parsed `Program` CST.
#[inline]
pub fn parse_file_with_settings<'arena>(
    arena: &'arena LocalArena,
    file: &File,
    settings: ParserSettings,
) -> &'arena Program<'arena> {
    parse_file_with_dialect(arena, file, Dialect::of(file), settings)
}

/// Parses the given file in `dialect`, whatever its name, with custom settings, and returns the program CST.
///
/// A caller that already knows the dialect, such as the PHP engine compiling a PHP# file, passes it here. Every other
/// caller lets [`parse_file_with_settings`] choose it from the file name.
///
/// # Parameters
///
/// - `arena`: The memory arena for allocations.
/// - `file`: The file to parse.
/// - `dialect`: The dialect to parse the file in.
/// - `settings`: The parser settings.
///
/// # Returns
///
/// The parsed `Program` CST.
pub fn parse_file_with_dialect<'arena>(
    arena: &'arena LocalArena,
    file: &File,
    dialect: Dialect,
    settings: ParserSettings,
) -> &'arena Program<'arena> {
    let file_id = file.file_id();
    let source_text = arena.alloc_slice_copy(file.sharp_source());
    let mut parser = Parser::for_dialect(arena, file_id, source_text, dialect, settings);
    parser.report_lowering_errors(file);

    parser.parse(source_text, file_id)
}

/// Parses the given PHP file content and returns the program CST.
///
/// # Parameters
///
/// - `arena`: The memory arena for allocations.
/// - `file_id`: The ID of the file being parsed.
/// - `content`: The content to parse.
///
/// # Returns
///
/// The parsed `Program` CST.
pub fn parse_file_content<'arena>(
    arena: &'arena LocalArena,
    file_id: FileId,
    content: &[u8],
) -> &'arena Program<'arena> {
    let source_text = arena.alloc_slice_copy(content);
    Parser::new(arena, file_id, source_text, ParserSettings::default()).parse(source_text, file_id)
}

/// Parses the given PHP file content with custom settings and returns the program CST.
///
/// # Parameters
///
/// - `arena`: The memory arena for allocations.
/// - `file_id`: The ID of the file being parsed.
/// - `content`: The content to parse.
/// - `settings`: The parser settings.
///
/// # Returns
///
/// The parsed `Program` CST.
pub fn parse_file_content_with_settings<'arena>(
    arena: &'arena LocalArena,
    file_id: FileId,
    content: &[u8],
    settings: ParserSettings,
) -> &'arena Program<'arena> {
    let source_text = arena.alloc_slice_copy(content);
    Parser::new(arena, file_id, source_text, settings).parse(source_text, file_id)
}
