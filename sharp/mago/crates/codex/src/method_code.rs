//! A PHP# method's code as the build compares it, so the same code is found under any names.
//!
//! It is its parameter types, its return type, `async`, its effects and its body, without formatting and comments, with
//! its parameters and locals numbered and every other name as the declaration it resolves to.

use std::hash::BuildHasher;
use std::hash::Hash;
use std::hash::Hasher;

use mago_database::file::FileId;
use mago_hash::FixedState;
use mago_hash::HashMap;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::binding::php_method_name;
use mago_span::HasSpan;
use mago_span::Position;
use mago_span::Span;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::lexer::Lexer;
use mago_syntax::settings::LexerSettings;
use mago_syntax::token::TokenKind;
use mago_syntax_core::input::Input;
use mago_word::Word;

/// A method of fewer tokens says less than the name of the method that would replace it.
pub const SHORTEST_METHOD: u32 = 20;

/// A block stands twice when this many tokens in a row do: SonarQube's duplicated block.
pub const BLOCK: usize = 100;

/// A block also covers at least this many lines.
pub const BLOCK_LINES: i32 = 10;

/// One method of a file, with its code.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MethodEntry {
    pub class: Word,
    pub method: Word,
    pub code: MethodCode,
}

/// What one method's code is, without where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MethodCode {
    /// The hash of the whole method.
    pub hash: u64,
    /// How many tokens it has.
    pub length: u32,
    /// The tokens of its body, kept when it is long enough to hold a block.
    pub body: Vec<CodeToken>,
    /// Each block of [`BLOCK`] tokens that starts at a statement, as its hash and its first token in `body`.
    pub blocks: Vec<(u64, u32)>,
}

/// One token of a method's body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CodeToken {
    /// The hash of the token as it is compared, or zero for a parameter or a local.
    pub text: u64,
    /// Which parameter or local of the method it names, from one, or zero for any other token.
    pub local: u32,
    /// Its line, from the line the method's name is on.
    pub line: i32,
    /// Where it starts, from where the method's name does. A token before the name has zero.
    pub offset: u32,
}

/// The tokens of one file, which each method's code is read from.
pub(crate) struct FileTokens<'arena> {
    tokens: Vec<(u32, &'arena [u8])>,
    /// Where each line after the first starts.
    lines: Vec<u32>,
}

impl<'arena> FileTokens<'arena> {
    pub(crate) fn new(file_id: FileId, source: &'arena [u8]) -> Self {
        let mut lexer = Lexer::sharp(Input::new(file_id, source), LexerSettings::default());
        let mut tokens = Vec::new();
        // A file that doesn't parse reports its parse error, so its code is compared up to the first such token.
        while let Some(Ok(token)) = lexer.advance() {
            if token.kind != TokenKind::Whitespace && !token.kind.is_comment() {
                tokens.push((token.start.offset, token.value));
            }
        }
        let breaks = source.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
        let lines = breaks.map(|(at, _)| at as u32 + 1).collect();

        Self { tokens, lines }
    }

    fn line(&self, offset: u32) -> i32 {
        self.lines.partition_point(|start| *start <= offset) as i32
    }

    fn between(&self, start: u32, end: u32) -> &[(u32, &'arena [u8])] {
        let from = self.tokens.partition_point(|(at, _)| *at < start);
        let to = self.tokens.partition_point(|(at, _)| *at < end);

        &self.tokens[from..to.max(from)]
    }

    /// The code of `method`, which `class` declares, or none when it has no body. A member of an extension block takes
    /// the block's `receiver` as its first parameter.
    pub(crate) fn method(
        &self,
        method: &Method<'_>,
        class: &[u8],
        receiver: Option<Span>,
        names: &ResolvedNames<'_>,
    ) -> Option<MethodCode> {
        if matches!(method.body, MethodBody::Abstract(_)) {
            return None;
        }

        let body = method.body.span();
        let name = method.name.span;
        let start = method.return_type_hint.as_ref().map_or(name.start.offset, |hint| hint.span().start.offset);
        let is_async = method.modifiers.iter().any(|modifier| matches!(modifier, Modifier::Async(_)));
        let first_line = self.line(name.start.offset);

        let mut locals: HashMap<u32, u32> = HashMap::default();
        let mut whole = Vec::new();
        let mut body_tokens = Vec::new();
        let mut offsets = Vec::new();
        // A constructor declares and initializes its own class, so two classes' constructors never hold one code.
        if php_method_name(method) == b"__construct" {
            whole.push(CodeToken { text: hash_of_class(class), local: 0, line: 0, offset: 0 });
        }
        let receiver = receiver.map(|span| self.between(span.start.offset, span.end.offset)).unwrap_or_default();
        for &(offset, value) in receiver.iter().chain(self.between(start, body.end.offset)) {
            if offset == name.start.offset {
                continue;
            }

            let line = self.line(offset) - first_line;
            let from_name = offset.saturating_sub(name.start.offset);
            let binding = names.binding(&Position::new(offset));
            let declaration = match binding {
                Some(Binding::Local(local)) => Some(local.declaration.start.offset),
                Some(Binding::TypeParameter { declaration }) => Some(declaration.start.offset),
                _ => None,
            };
            let token = if let Some(declaration) = declaration {
                let next = locals.len() as u32 + 1;

                CodeToken { text: 0, local: *locals.entry(declaration).or_insert(next), line, offset: from_name }
            } else {
                let mut hasher = FixedState::default().build_hasher();
                // Two classes that each read their own members don't hold one code.
                if matches!(binding, Some(Binding::This | Binding::Member | Binding::Field)) {
                    class.hash(&mut hasher);
                }
                names.resolve(&Position::new(offset)).unwrap_or(value).hash(&mut hasher);

                CodeToken { text: hasher.finish().max(1), local: 0, line, offset: from_name }
            };
            whole.push(token);
            if offset >= body.start.offset {
                body_tokens.push(token);
                offsets.push(offset);
            }
        }

        let hash = hash_of(&whole, is_async);
        let length = whole.len() as u32;
        let mut blocks = Vec::new();
        if body_tokens.len() >= BLOCK {
            let mut statements = Vec::new();
            statement_starts(Node::MethodBody(&method.body), &mut statements);
            statements.sort_unstable();
            statements.dedup();
            for statement in statements {
                let first = offsets.partition_point(|offset| *offset < statement);
                let Some(window) = body_tokens.get(first..first + BLOCK) else { break };
                if window[BLOCK - 1].line - window[0].line + 1 >= BLOCK_LINES {
                    blocks.push((hash_of(window, false), first as u32));
                }
            }
        }
        if blocks.is_empty() {
            body_tokens = Vec::new();
        }

        Some(MethodCode { hash, length, body: body_tokens, blocks })
    }
}

fn hash_of_class(class: &[u8]) -> u64 {
    FixedState::default().hash_one(class)
}

/// Records where each statement below `node` starts.
fn statement_starts(node: Node, starts: &mut Vec<u32>) {
    if let Node::Statement(statement) = node {
        starts.push(statement.span().start.offset);
    }
    for child in node.children() {
        statement_starts(child, starts);
    }
}

/// The hash of `tokens`, with their locals numbered by where each first stands among them.
fn hash_of(tokens: &[CodeToken], is_async: bool) -> u64 {
    let mut hasher = FixedState::default().build_hasher();
    is_async.hash(&mut hasher);
    let mut numbers: HashMap<u32, u32> = HashMap::default();
    for token in tokens {
        token.text.hash(&mut hasher);
        if token.local != 0 {
            let next = numbers.len() as u32 + 1;
            numbers.entry(token.local).or_insert(next).hash(&mut hasher);
        }
    }

    hasher.finish()
}
