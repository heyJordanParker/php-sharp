use mago_database::file::FileId;
use mago_database::file::HasFileId;
use mago_span::Position;
use mago_syntax_core::input::Input;
use mago_syntax_core::utils::is_part_of_identifier;
use mago_syntax_core::utils::is_start_of_identifier;
use mago_syntax_core::utils::read_digits_of_base;

use crate::token::Token;
use crate::token::TokenKind;

const TAG_TABLE: [bool; 256] = {
    let mut table = [false; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = matches!(i as u8, b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-' | b'\\');
        i += 1;
    }

    table
};

#[inline]
const fn is_identifier_start(byte: u8) -> bool {
    is_start_of_identifier(&byte) || byte >= 0x80
}

#[derive(Debug)]
pub struct DocblockLexer<'arena> {
    input: Input<'arena>,
    inline_code: Option<usize>,
}

impl<'arena> DocblockLexer<'arena> {
    #[inline]
    #[must_use]
    pub fn new(input: Input<'arena>) -> DocblockLexer<'arena> {
        DocblockLexer { input, inline_code: None }
    }

    #[inline]
    #[must_use]
    pub fn has_reached_eof(&self) -> bool {
        self.input.has_reached_eof()
    }

    #[inline]
    #[must_use]
    pub fn current_position(&self) -> Position {
        self.input.current_position()
    }

    #[inline]
    pub fn advance(&mut self) -> Option<Token<'arena>> {
        if self.input.has_reached_eof() {
            return None;
        }

        let start = self.input.current_position();
        let whitespaces = self.input.consume_whitespaces();
        if !whitespaces.is_empty() {
            if memchr::memchr2(b'\n', b'\r', whitespaces).is_some() {
                self.inline_code = None;
            }

            return Some(Token::new(TokenKind::Whitespace, whitespaces, start));
        }

        let remaining = self.input.read_remaining();
        let first = remaining[0];
        let second = remaining.get(1).copied();

        let (kind, length) = match first {
            b'|' => (TokenKind::Pipe, 1),
            b'&' => (TokenKind::Ampersand, 1),
            b'?' => (TokenKind::Question, 1),
            b'!' => (TokenKind::Bang, 1),
            b'(' => (TokenKind::LeftParenthesis, 1),
            b')' => (TokenKind::RightParenthesis, 1),
            b'<' => (TokenKind::LeftAngleBracket, 1),
            b'>' => (TokenKind::RightAngleBracket, 1),
            b'[' => (TokenKind::LeftBracket, 1),
            b']' => (TokenKind::RightBracket, 1),
            b'{' => (TokenKind::LeftBrace, 1),
            b'}' => (TokenKind::RightBrace, 1),
            b',' => (TokenKind::Comma, 1),
            b':' if second == Some(b':') => (TokenKind::ColonColon, 2),
            b':' => (TokenKind::Colon, 1),
            b'=' if second == Some(b'>') => (TokenKind::DoubleArrow, 2),
            b'=' => (TokenKind::Equals, 1),
            b'*' => self.read_asterisk(remaining),
            b'.' if remaining.get(..3) == Some(b"...") => (TokenKind::Ellipsis, 3),
            b'.' if second.is_some_and(|b| b.is_ascii_digit()) => self.read_number(),
            b'-' if second == Some(b'>') => (TokenKind::Arrow, 2),
            b'-' => (TokenKind::Minus, 1),
            b'+' => (TokenKind::Plus, 1),
            b'`' => (TokenKind::Backtick, remaining.iter().take_while(|&&byte| byte == b'`').count()),
            b'/' if self.inline_code.is_none() => self.read_slash(remaining),
            b'\'' | b'"' if self.inline_code.is_none() => self.read_string(first),
            b'$' => self.read_variable().unwrap_or_else(|| self.read_other()),
            b'@' => self.read_tag().unwrap_or_else(|| self.read_other()),
            b'0'..=b'9' => self.read_number(),
            b'\\' if second.is_some_and(is_identifier_start) => (TokenKind::Identifier, self.read_identifier()),
            b if is_identifier_start(b) => (TokenKind::Identifier, self.read_identifier()),
            _ => self.read_other(),
        };

        if kind == TokenKind::Backtick {
            match self.inline_code {
                None => self.inline_code = Some(length),
                Some(open) if open == length => self.inline_code = None,
                Some(_) => {}
            }
        }

        let value = self.input.consume(length);

        Some(Token::new(kind, value, start))
    }

    #[inline]
    fn read_slash(&self, remaining: &[u8]) -> (TokenKind, usize) {
        if remaining.get(1) == Some(&b'/') && self.at_line_comment_boundary() {
            return self.read_line_comment();
        }

        if remaining.get(..3) == Some(b"/**")
            && let Some(after) = remaining.get(3).copied()
            && after.is_ascii_whitespace()
        {
            return (TokenKind::OpeningMarker, if after == b' ' { 4 } else { 3 });
        }

        self.read_other()
    }

    #[inline]
    fn read_asterisk(&self, remaining: &[u8]) -> (TokenKind, usize) {
        let mut i: usize = 0;
        while remaining.get(i) == Some(&b'*') {
            i += 1;
        }

        if remaining.get(i) == Some(&b'/') { (TokenKind::ClosingMarker, i + 1) } else { (TokenKind::Asterisk, 1) }
    }

    #[inline]
    fn is_closing_marker(&self, slice: &[u8]) -> bool {
        let mut i: usize = 0;
        while slice.get(i) == Some(&b'*') {
            i += 1;
        }

        slice.get(i) == Some(&b'/')
    }

    /// A `//` only opens a line comment when it stands at the start of the
    /// (meaningful) line — i.e. the byte before it is whitespace, or it is the
    /// very start of the input. When `//` is stuck to other text (e.g. the
    /// `://` in a `https://` URL), it is not a comment and is lexed as text.
    #[inline]
    fn at_line_comment_boundary(&self) -> bool {
        let offset = self.input.current_offset();

        offset == 0 || self.input.read_at(offset - 1).is_ascii_whitespace()
    }

    #[inline]
    fn read_line_comment(&self) -> (TokenKind, usize) {
        let tail = &self.input.read_remaining()[2..];

        let newline = memchr::memchr2(b'\n', b'\r', tail);
        let marker = memchr::memmem::find(tail, b"*/").map(|mut m| {
            while m > 0 && tail[m - 1] == b'*' {
                m -= 1;
            }

            m
        });

        let stop = match (newline, marker) {
            (Some(newline), Some(marker)) => newline.min(marker),
            (Some(stop), None) | (None, Some(stop)) => stop,
            (None, None) => tail.len(),
        };

        (TokenKind::LineComment, 2 + stop)
    }

    #[inline]
    fn read_other(&self) -> (TokenKind, usize) {
        let remaining = self.input.read_remaining();
        let mut length = 0;

        while length < remaining.len() {
            let byte = remaining[length];

            if byte.is_ascii_whitespace() || byte == b'{' || byte == b'}' || byte == b'`' {
                break;
            }

            if byte == b'*' && self.is_closing_marker(&remaining[length..]) {
                break;
            }

            length += 1;
        }

        (TokenKind::Other, length.max(1))
    }

    #[inline]
    fn read_identifier(&self) -> usize {
        let remaining = self.input.read_remaining();
        let total = remaining.len();
        let mut length = 0;

        loop {
            let (segment, ends_with_namespace_separator) = self.input.scan_identifier(length);
            length += segment;

            if ends_with_namespace_separator {
                length += 1;
                continue;
            }

            let mut consumed_hyphen = false;
            while length < total && remaining[length] == b'-' && remaining.get(length + 1) != Some(&b'>') {
                length += 1;
                consumed_hyphen = true;
            }

            if !consumed_hyphen || !remaining.get(length).is_some_and(is_part_of_identifier) {
                break;
            }
        }

        length
    }

    #[inline]
    fn read_variable(&self) -> Option<(TokenKind, usize)> {
        let remaining = self.input.read_remaining();

        if remaining.get(..5) == Some(b"$this") && remaining.get(5).is_none_or(|b| !is_part_of_identifier(b)) {
            return Some((TokenKind::ThisVariable, 5));
        }

        if remaining.get(1).copied().is_some_and(is_identifier_start) {
            let (name, _) = self.input.scan_identifier(1);

            return Some((TokenKind::Variable, 1 + name));
        }

        None
    }

    #[inline]
    fn read_tag(&self) -> Option<(TokenKind, usize)> {
        let remaining = self.input.read_remaining();

        if remaining.get(1).is_none_or(|byte| !byte.is_ascii_alphabetic()) {
            return None;
        }

        let mut length = 1 + self.input.scan_while(1, &TAG_TABLE);

        if remaining.get(length) == Some(&b':')
            && remaining.get(length + 1).is_some_and(|byte| byte.is_ascii_alphabetic())
        {
            length += 1 + self.input.scan_while(length + 1, &TAG_TABLE);
        }

        Some((TokenKind::Tag, length))
    }

    #[inline]
    fn read_string(&self, quote: u8) -> (TokenKind, usize) {
        let remaining = self.input.read_remaining();
        let mut index = 1;

        while let Some(tail) = remaining.get(index..) {
            let Some(stop) = memchr::memchr2(quote, b'\\', tail) else {
                break;
            };

            if memchr::memchr2(b'\r', b'\n', tail).is_some_and(|newline| newline < stop) {
                break;
            }

            if tail[stop] == quote {
                let kind = if quote == b'\'' { TokenKind::SingleQuotedString } else { TokenKind::DoubleQuotedString };

                return (kind, index + stop + 1);
            }

            if tail.get(stop + 1).is_none_or(|byte| matches!(byte, b'\r' | b'\n')) {
                break;
            }

            index += stop + 2;
        }

        let rest = &remaining[1..];
        let mut end = rest.len();
        if let Some(newline) = memchr::memchr2(b'\n', b'\r', rest) {
            end = end.min(newline);
        }

        if let Some(marker) = memchr::memmem::find(rest, b"*/") {
            let mut m = marker;
            while m > 0 && rest[m - 1] == b'*' {
                m -= 1;
            }

            end = end.min(m);
        }

        (TokenKind::PartialString, 1 + end)
    }

    #[inline]
    fn read_number(&self) -> (TokenKind, usize) {
        let remaining = self.input.read_remaining();
        let mut length = 0;
        let mut is_float = false;

        if remaining.get(length) == Some(&b'0')
            && let Some(base) = remaining.get(length + 1).copied().and_then(|byte| match byte {
                b'b' | b'B' => Some(2u8),
                b'o' | b'O' => Some(8u8),
                b'x' | b'X' => Some(16u8),
                _ => None,
            })
        {
            let after_prefix = length + 2;
            let end = read_digits_of_base(&self.input, after_prefix, base);
            if end > after_prefix {
                return (TokenKind::LiteralInteger, end);
            }
        }

        length = read_digits_of_base(&self.input, length, 10);

        if remaining.get(length) == Some(&b'.') && remaining.get(length + 1).is_some_and(u8::is_ascii_digit) {
            is_float = true;
            length = read_digits_of_base(&self.input, length + 1, 10);
        }

        if matches!(remaining.get(length).copied(), Some(b'e' | b'E')) {
            let mut exponent = length + 1;
            if matches!(remaining.get(exponent).copied(), Some(b'+' | b'-')) {
                exponent += 1;
            }

            if remaining.get(exponent).is_some_and(u8::is_ascii_digit) {
                is_float = true;
                length = read_digits_of_base(&self.input, exponent, 10);
            }
        }

        if is_float { (TokenKind::LiteralFloat, length) } else { (TokenKind::LiteralInteger, length) }
    }
}

impl HasFileId for DocblockLexer<'_> {
    #[inline]
    fn file_id(&self) -> FileId {
        self.input.file_id()
    }
}
