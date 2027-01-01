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
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_names::binding::php_method_name;
use mago_span::HasSpan;
use mago_span::Position;
use mago_span::Span;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Block;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LocalTarget;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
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
        let mut read = Vec::new();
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
            read.push(ReadToken { at: offset, token, dropped: false });
        }
        OneForm::of(self, method, names, &mut read);

        let mut whole = Vec::new();
        let mut body_tokens = Vec::new();
        let mut offsets = Vec::new();
        // A constructor declares and initializes its own class, so two classes' constructors never hold one code.
        if php_method_name(method) == b"__construct" {
            whole.push(CodeToken { text: hash_of_class(class), local: 0, line: 0, offset: 0 });
        }
        for ReadToken { at, token, .. } in read.into_iter().filter(|read| !read.dropped) {
            whole.push(token);
            if at >= body.start.offset {
                body_tokens.push(token);
                offsets.push(at);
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

/// One token of a method, with where its file writes it.
struct ReadToken {
    at: u32,
    token: CodeToken,
    dropped: bool,
}

/// Writes a method's tokens one way where PHP# writes one code two ways: a body of one `return` or one expression as the
/// expression body of it, the operands of an operator whose order changes nothing in one order, and `>` as `<`.
struct OneForm<'run, 'arena> {
    file: &'run FileTokens<'arena>,
    names: &'run ResolvedNames<'arena>,
    /// Where each token starts, in the order the file writes them.
    starts: Vec<u32>,
    /// Where each parameter and local declared `int` or `float` is declared.
    numbers: HashSet<u32>,
}

impl<'run, 'arena> OneForm<'run, 'arena> {
    fn of(
        file: &'run FileTokens<'arena>,
        method: &Method<'_>,
        names: &'run ResolvedNames<'arena>,
        read: &mut [ReadToken],
    ) {
        let starts = read.iter().map(|read| read.at).collect();
        let mut form = Self { file, names, starts, numbers: HashSet::default() };
        form.declarations(Node::Method(method));
        form.body(method, read);
        form.walk(Node::MethodBody(&method.body), read);
    }

    fn declarations(&mut self, node: Node) {
        let declared = match node {
            Node::FunctionLikeParameter(parameter) => {
                parameter.hint.as_ref().map(|hint| (hint.span(), parameter.variable.span))
            }
            Node::LocalDeclaration(local) => match (local.hint, &local.target) {
                (Some(hint), LocalTarget::Name(name)) => Some((hint.span(), name.span)),
                _ => None,
            },
            _ => None,
        };
        if let Some((hint, name)) = declared
            && matches!(self.file.between(hint.start.offset, hint.end.offset), [(_, b"int" | b"float")])
        {
            self.numbers.insert(name.start.offset);
        }
        for child in node.children() {
            self.declarations(child);
        }
    }

    /// The index of the first token at or after `offset`.
    fn token(&self, offset: u32) -> usize {
        self.starts.partition_point(|start| *start < offset)
    }

    /// Writes `{ return value; }` and `{ call(); }` as `=> value;` and `=> call();`.
    fn body(&self, method: &Method<'_>, read: &mut [ReadToken]) {
        let MethodBody::Concrete(block) = &method.body else {
            return;
        };
        let Some(returned) = only_statement(block) else {
            return;
        };

        let open = self.token(block.left_brace.start.offset);
        read[open].token.text = text_of(b"=>");
        read[self.token(block.right_brace.start.offset)].dropped = true;
        if let Some(keyword) = returned {
            read[self.token(keyword.start.offset)].dropped = true;
        }
    }

    fn walk(&self, node: Node, read: &mut [ReadToken]) {
        for child in node.children() {
            self.walk(child, read);
        }

        match node {
            // A lambda's block of one statement is its expression.
            Node::Closure(closure) => {
                if let Some(returned) = only_statement(&closure.body) {
                    let block = &closure.body;
                    read[self.token(block.left_brace.start.offset)].dropped = true;
                    read[self.token(block.right_brace.start.offset)].dropped = true;
                    read[self.token(block.right_brace.start.offset) - 1].dropped = true;
                    if let Some(keyword) = returned {
                        read[self.token(keyword.start.offset)].dropped = true;
                    }
                }
            }
            Node::Binary(binary) => self.binary(binary, read),
            _ => {}
        }
    }

    fn binary(&self, binary: &Binary<'_>, read: &mut [ReadToken]) {
        let (mirrored, commutes) = match binary.operator {
            BinaryOperator::Equal(_)
            | BinaryOperator::NotEqual(_)
            | BinaryOperator::Identical(_)
            | BinaryOperator::NotIdentical(_)
            | BinaryOperator::And(_)
            | BinaryOperator::Or(_) => (None, true),
            // `+` also joins strings, and a `*` of two objects runs their operator, so one side shows it is a number.
            BinaryOperator::Addition(_) | BinaryOperator::Multiplication(_) => {
                (None, self.is_number(binary.lhs) || self.is_number(binary.rhs))
            }
            BinaryOperator::GreaterThan(_) => (Some(b"<".as_slice()), false),
            BinaryOperator::GreaterThanOrEqual(_) => (Some(b"<=".as_slice()), false),
            _ => return,
        };
        // A call or an assignment on either side may act or throw, so the order they run in is part of the code.
        if (mirrored.is_none() && !commutes) || acts(Node::Expression(binary.lhs)) || acts(Node::Expression(binary.rhs))
        {
            return;
        }

        let (left, right) = (binary.lhs.span(), binary.rhs.span());
        let (start, end) = (self.token(left.start.offset), self.token(right.end.offset));
        let (left_end, right_start) = (self.token(left.end.offset), self.token(right.start.offset));
        let code = |range: &[ReadToken]| -> Vec<(u64, u32)> {
            range.iter().filter(|read| !read.dropped).map(|read| (read.token.text, read.token.local)).collect()
        };
        if let Some(operator) = mirrored {
            read[left_end].token.text = text_of(operator);
        } else if code(&read[start..left_end]) <= code(&read[right_start..end]) {
            return;
        }

        // `left operator right` becomes `right operator left`.
        let operands = &mut read[start..end];
        operands.rotate_left(right_start - start);
        operands[end - right_start..].rotate_left(left_end - start);
    }

    /// Whether `expression` is a number by what it writes: a number, a local declared `int` or `float`, or arithmetic
    /// on one.
    fn is_number(&self, expression: &Expression<'_>) -> bool {
        match expression {
            Expression::Literal(Literal::Integer(_) | Literal::Float(_)) => true,
            Expression::Parenthesized(inner) => self.is_number(inner.expression),
            Expression::Binary(binary) if binary.operator.is_multiplicative() => {
                self.is_number(binary.lhs) || self.is_number(binary.rhs)
            }
            _ => matches!(
                self.names.binding(&Position::new(expression.span().start.offset)),
                Some(Binding::Local(local)) if self.numbers.contains(&local.declaration.start.offset)
                    && self.file.between(expression.span().start.offset, expression.span().end.offset).len() == 1
            ),
        }
    }
}

/// The one statement `block` holds, when it returns a value or runs an expression: its `return`, if it writes one.
fn only_statement(block: &Block<'_>) -> Option<Option<Span>> {
    match block.statements.as_slice() {
        [Statement::Return(statement)] => statement.value.map(|_| Some(statement.r#return.span)),
        [Statement::Expression(_)] => Some(None),
        _ => None,
    }
}

/// Whether anything below `node` calls, creates, assigns, throws or awaits.
fn acts(node: Node) -> bool {
    let acts_itself = match node {
        Node::Call(_)
        | Node::Instantiation(_)
        | Node::Assignment(_)
        | Node::Yield(_)
        | Node::Throw(_)
        | Node::Pipe(_)
        | Node::Clone(_)
        | Node::Construct(_)
        | Node::PartialApplication(_)
        | Node::UnaryPostfix(_) => true,
        Node::UnaryPrefix(prefix) => {
            prefix.operator.is_increment_or_decrement() || matches!(prefix.operator, UnaryPrefixOperator::Await(_))
        }
        _ => false,
    };

    acts_itself || node.children().into_iter().any(acts)
}

fn text_of(value: &[u8]) -> u64 {
    FixedState::default().hash_one(value).max(1)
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
