//! Zend/zend_ini_scanner.l and zend_ini_parser.y, and `parse_ini_string`'s arrays of ext/standard/basic_functions.c.

use memchr::memchr;
use memchr::memchr2_iter;
use memchr::memchr3;

use crate::Warn;
use crate::defined;
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::number;
use crate::process;
use crate::value::Key;
use crate::value::Text;

/// PHP's `INI_SCANNER_NORMAL`, `INI_SCANNER_RAW` and `INI_SCANNER_TYPED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Raw,
    Typed,
}

impl Mode {
    /// The mode of PHP's number.
    #[must_use]
    pub fn of(mode: i64) -> Option<Self> {
        match mode {
            0 => Some(Self::Normal),
            1 => Some(Self::Raw),
            2 => Some(Self::Typed),
            _ => None,
        }
    }
}

/// PHP's `parse_ini_string` and `parse_ini_file` of `text`, or `None` once it has warned of a syntax error in `file`.
pub fn parse(text: &[u8], sections: bool, mode: Mode, file: &[u8], warn: &mut Warn<'_>) -> Option<Array> {
    let mut parser = Parser { lexer: Lexer::new(text, mode), peeked: None, mode, warn };
    let mut built = Built { sections, root: Array::new(), section: None };
    match parser.statements(&mut built) {
        Ok(()) => Some(built.finish()),
        Err(expected) => {
            let found = parser.peek().kind.name();
            let line = parser.lexer.line;
            let file = String::from_utf8_lossy(file);
            (parser.warn)(&format!("syntax error, unexpected {found}{expected} in {file} on line {line}\n"));

            None
        }
    }
}

/// The array the statements build.
struct Built {
    sections: bool,
    root: Array,
    /// The section the entries go to, and its name, once one has started.
    section: Option<(Key, Array)>,
}

impl Built {
    fn start(&mut self, name: &[u8]) {
        if !self.sections {
            return;
        }
        self.close();
        let key = key_of(&Text::new(name.to_vec()));
        self.root.insert(key.clone(), Mixed::Array(Array::new()));
        self.section = Some((key, Array::new()));
    }

    fn close(&mut self) {
        if let Some((key, entries)) = self.section.take() {
            self.root.insert(key, Mixed::Array(entries));
        }
    }

    fn finish(mut self) -> Array {
        self.close();

        self.root
    }

    fn entries(&mut self) -> &mut Array {
        match &mut self.section {
            Some((_, entries)) => entries,
            None => &mut self.root,
        }
    }

    fn entry(&mut self, name: &[u8], value: Mixed) {
        self.entries().insert(key_of(&Text::new(name.to_vec())), value);
    }

    /// `name[offset]=value`, where an empty offset appends.
    fn offset(&mut self, name: &[u8], offset: &[u8], value: Mixed) {
        let key = index(name).map_or_else(|| Key::Text(Text::new(name.to_vec())), Key::Word);
        let entries = self.entries();
        let mut held = match entries.get(&key) {
            Some(Mixed::Array(held)) => held,
            _ => Array::new(),
        };
        if offset.is_empty() {
            held.push(value);
        } else {
            held.insert(key_of(&Text::new(offset.to_vec())), value);
        }
        entries.insert(key, Mixed::Array(held));
    }
}

/// The int the name of an offset entry is, where PHP reads it as one.
fn index(name: &[u8]) -> Option<i64> {
    if name.len() > 1 && name[0] == b'0' || !number::is_numeric(name) {
        return None;
    }
    let (written, float) = number::numeric_prefix(name)?;

    written.parse().ok().filter(|_| !float)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    End,
    Section,
    Raw,
    Constant,
    Number,
    Text,
    Whitespace,
    Label,
    Offset,
    DollarCurly,
    VarName,
    Quoted,
    Fallback,
    True,
    False,
    Null,
    EndOfLine,
    /// A character that is its own token.
    Char(u8),
}

impl Kind {
    /// What PHP's parser calls the token in its errors.
    fn name(self) -> String {
        let name = match self {
            Self::End => "end of file",
            Self::Section => "TC_SECTION",
            Self::Raw => "TC_RAW",
            Self::Constant => "TC_CONSTANT",
            Self::Number => "TC_NUMBER",
            Self::Text => "TC_STRING",
            Self::Whitespace => "TC_WHITESPACE",
            Self::Label => "TC_LABEL",
            Self::Offset => "TC_OFFSET",
            Self::DollarCurly => "TC_DOLLAR_CURLY",
            Self::VarName => "TC_VARNAME",
            Self::Quoted => "TC_QUOTED_STRING",
            Self::Fallback => "TC_FALLBACK",
            Self::True => "BOOL_TRUE",
            Self::False => "BOOL_FALSE",
            Self::Null => "NULL_NULL",
            Self::EndOfLine => "END_OF_LINE",
            Self::Char(b'\'') => "'\\''",
            Self::Char(byte) => return format!("'{}'", char::from(byte)),
        };

        name.to_owned()
    }

    /// Whether the token is a piece of a value written without quotes.
    const fn is_literal(self) -> bool {
        matches!(self, Self::Raw | Self::Constant | Self::Number | Self::Text | Self::Whitespace)
    }
}

#[derive(Debug, Clone)]
struct Token {
    kind: Kind,
    text: Vec<u8>,
    /// Whether `INI_SCANNER_TYPED` gives the token's own type, which it does in a value.
    typed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Initial,
    Offset,
    SectionValue,
    SectionRaw,
    Value,
    Raw,
    Quotes,
    VarName,
    Fallback,
}

struct Lexer<'text> {
    text: &'text [u8],
    at: usize,
    state: State,
    held: Vec<State>,
    mode: Mode,
    line: u32,
}

impl<'text> Lexer<'text> {
    fn new(text: &'text [u8], mode: Mode) -> Self {
        let at = if text.len() > 3 && text.starts_with(b"\xef\xbb\xbf") { 3 } else { 0 };

        Self { text, at, state: State::Initial, held: Vec::new(), mode, line: 1 }
    }

    /// The byte at `at`, and 0 past the end, as PHP's buffer has it.
    fn byte(&self, at: usize) -> u8 {
        self.text.get(at).copied().unwrap_or(0)
    }

    /// How many bytes from `at` on `taken` says yes to.
    fn run(&self, at: usize, taken: impl Fn(u8) -> bool) -> usize {
        self.text.get(at..).map_or(0, |rest| rest.iter().position(|&byte| !taken(byte)).unwrap_or(rest.len()))
    }

    fn blanks(&self, at: usize) -> usize {
        self.run(at, |byte| matches!(byte, b' ' | b'\t'))
    }

    fn newline(&self, at: usize) -> usize {
        match self.byte(at) {
            b'\r' if self.byte(at + 1) == b'\n' => 2,
            b'\r' | b'\n' => 1,
            _ => 0,
        }
    }

    fn push(&mut self, state: State) {
        self.held.push(self.state);
        self.state = state;
    }

    fn pop(&mut self) {
        self.state = self.held.pop().unwrap_or(State::Initial);
    }

    fn token(&self, kind: Kind, text: &[u8]) -> Token {
        let typed = self.mode == Mode::Typed && matches!(self.state, State::Value | State::Raw);

        Token { kind, text: text.to_vec(), typed }
    }

    /// The token at the cursor: the longest one a rule of the state matches, the first of those as long.
    fn next(&mut self) -> Token {
        loop {
            if self.at >= self.text.len() {
                let kind = if matches!(self.state, State::Value | State::Raw) { Kind::EndOfLine } else { Kind::End };
                if kind == Kind::EndOfLine {
                    self.state = State::Initial;
                }
                return self.token(kind, b"");
            }
            let found = match self.state {
                State::Initial => self.initial(),
                State::Offset => Some(self.offset()),
                State::SectionValue => Some(self.section_value()),
                State::SectionRaw => Some(self.section_raw()),
                State::Value => Some(self.value()),
                State::Raw => self.raw(),
                State::Quotes => Some(self.quotes()),
                State::VarName => Some(self.var_name()),
                State::Fallback => Some(self.fallback()),
            };
            if let Some(token) = found {
                return token;
            }
        }
    }

    /// One byte as its own token.
    fn char(&mut self) -> Token {
        let byte = self.byte(self.at);
        self.at += 1;

        self.token(Kind::Char(byte), b"")
    }

    /// What no rule of the state matches ends the file.
    fn stuck(&mut self) -> Token {
        self.at += 1;

        self.token(Kind::End, b"")
    }

    fn end_of_line(&mut self, length: usize) -> Token {
        self.at += length;
        self.state = State::Initial;
        self.line += 1;

        self.token(Kind::EndOfLine, b"")
    }

    /// The length of a comment that starts after blanks at the cursor, which its line's end closes.
    fn comment(&self) -> usize {
        let start = self.at + self.blanks(self.at);
        if self.byte(start) != b';' {
            return 0;
        }
        let end = start + self.run(start, |byte| byte != b'\r' && byte != b'\n');
        match self.newline(end) {
            0 => 0,
            newline => end + newline - self.at,
        }
    }

    /// The words that are `true`, `false` and `null`, with the blanks after them.
    fn word(&self) -> (usize, Kind, &'static [u8]) {
        let rest = &self.text[self.at..];
        for (word, kind, value) in [
            (&b"true"[..], Kind::True, &b"1"[..]),
            (b"on", Kind::True, b"1"),
            (b"yes", Kind::True, b"1"),
            (b"false", Kind::False, b""),
            (b"off", Kind::False, b""),
            (b"none", Kind::False, b""),
            (b"no", Kind::False, b""),
            (b"null", Kind::Null, b""),
        ] {
            if rest.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word)) {
                return (word.len() + self.blanks(self.at + word.len()), kind, value);
            }
        }

        (0, Kind::End, b"")
    }

    fn initial(&mut self) -> Option<Token> {
        let byte = self.byte(self.at);
        if byte == b'[' {
            self.at += 1;
            self.state = if self.mode == Mode::Raw { State::SectionRaw } else { State::SectionValue };
            return Some(self.token(Kind::Section, b""));
        }
        let blanks = self.blanks(self.at);
        let label = self.run(self.at, is_label);
        let offset = if label > 0 && self.byte(self.at + label) == b'[' {
            label + 1 + self.blanks(self.at + label + 1)
        } else {
            0
        };
        let (word, kind, value) = self.word();
        let assign =
            if self.byte(self.at + blanks) == b'=' { blanks + 1 + self.blanks(self.at + blanks + 1) } else { 0 };
        let comment = self.comment();
        let newline = match self.newline(self.at + blanks) {
            0 => 0,
            newline => blanks + newline,
        };
        let longest = [offset, word, label, assign, usize::from(is_token(byte)), blanks, newline, comment]
            .into_iter()
            .max()
            .unwrap_or(0);
        if longest == 0 {
            return Some(self.stuck());
        }
        let start = self.at;
        if offset == longest {
            self.at += offset;
            self.state = State::Offset;
            let name = trimmed(&self.text[start..start + label]);
            return Some(self.token(Kind::Offset, name));
        }
        if word == longest {
            self.at += word;
            return Some(self.token(kind, value));
        }
        if label == longest {
            self.at += label;
            let name = trimmed(&self.text[start..start + label]);
            return Some(self.token(Kind::Label, name));
        }
        if assign == longest {
            self.at += assign;
            self.state = if self.mode == Mode::Raw { State::Raw } else { State::Value };
            return Some(self.token(Kind::Char(b'='), b""));
        }
        if is_token(byte) && longest == 1 {
            return Some(self.char());
        }
        if blanks == longest {
            self.at += blanks;
            return None;
        }
        if newline == longest {
            self.at += newline;
            self.line += 1;
            return Some(self.token(Kind::EndOfLine, b""));
        }

        Some(self.end_of_line(comment))
    }

    /// A string in single quotes, which is read as it is written.
    fn single_quoted(&self) -> usize {
        if self.byte(self.at) != b'\'' {
            return 0;
        }
        match self.run(self.at + 1, |byte| byte != b'\'') {
            0 => 0,
            held if self.byte(self.at + 1 + held) == b'\'' => held + 2,
            _ => 0,
        }
    }

    fn constant(&self) -> usize {
        if !(self.byte(self.at).is_ascii_alphabetic() || self.byte(self.at) == b'_') {
            return 0;
        }

        self.run(self.at, |byte| byte.is_ascii_alphanumeric() || byte == b'_')
    }

    fn number(&self) -> usize {
        let digits = |at| self.run(at, |byte: u8| byte.is_ascii_digit());
        let sign = usize::from(self.byte(self.at) == b'-');
        let int = match digits(self.at + sign) {
            0 => 0,
            held => sign + held,
        };
        let whole = digits(self.at);
        let decimal = if self.byte(self.at + whole) == b'.' {
            let fraction = digits(self.at + whole + 1);
            if whole + fraction == 0 { 0 } else { whole + 1 + fraction }
        } else {
            0
        };

        int.max(decimal)
    }

    /// How many bytes from the cursor on are each one that `stops` does not name, a `$` with the byte after it unless
    /// that opens a variable, and, with `escapes`, a backslash with the byte after it.
    fn chars(&self, escapes: bool, stops: impl Fn(u8) -> bool) -> usize {
        let mut at = self.at;
        while at < self.text.len() {
            let byte = self.text[at];
            let next = self.byte(at + 1);
            if byte == b'$' {
                if next == b'\\' && at + 2 < self.text.len() {
                    at += 3;
                } else if next != b'{' && at + 1 < self.text.len() && next != 0 {
                    at += 2;
                } else {
                    break;
                }
            } else if escapes && byte == b'\\' {
                if at + 1 >= self.text.len() {
                    break;
                }
                at += 2;
            } else if stops(byte) {
                break;
            } else {
                at += 1;
            }
        }

        at - self.at
    }

    fn dollar_curly(&self) -> usize {
        if self.text[self.at..].starts_with(b"${") { 2 } else { 0 }
    }

    /// A `"` with the blanks before it, which opens a quoted string.
    fn opening_quote(&self) -> usize {
        let blanks = self.blanks(self.at);
        if self.byte(self.at + blanks) == b'"' { blanks + 1 } else { 0 }
    }

    fn taken(&mut self, kind: Kind, length: usize) -> Token {
        let start = self.at;
        self.at += length;

        self.token(kind, &self.text[start..self.at])
    }

    /// The tokens of a value, a fallback, an offset and a section name alike, with `rest` the other bytes of each.
    fn piece(&mut self, rest: usize, constants: bool) -> Option<Token> {
        let dollar = self.dollar_curly();
        let single = if self.state == State::Fallback { 0 } else { self.single_quoted() };
        let (constant, number) = if constants { (self.constant(), self.number()) } else { (0, 0) };
        let quote = self.opening_quote();
        let blanks = self.blanks(self.at);
        let longest = [single, dollar, constant, number, rest, quote, blanks].into_iter().max().unwrap_or(0);
        if longest == 0 {
            return None;
        }
        Some(if single == longest {
            let start = self.at;
            self.at += single;
            self.token(Kind::Raw, &self.text[start + 1..self.at - 1])
        } else if dollar == longest {
            self.at += dollar;
            self.push(State::VarName);
            self.token(Kind::DollarCurly, b"")
        } else if constant == longest {
            self.taken(Kind::Constant, constant)
        } else if number == longest {
            self.taken(Kind::Number, number)
        } else if rest == longest {
            self.taken(Kind::Text, rest)
        } else if quote == longest {
            self.at += quote;
            self.push(State::Quotes);
            self.token(Kind::Char(b'"'), b"")
        } else {
            self.taken(Kind::Whitespace, blanks)
        })
    }

    fn section_end(&mut self) -> Option<Token> {
        if self.byte(self.at) != b']' {
            return None;
        }
        self.at += 1;
        self.at += self.blanks(self.at);
        self.at += self.newline(self.at);
        self.state = State::Initial;
        self.line += 1;

        Some(self.token(Kind::Char(b']'), b""))
    }

    fn section_value(&mut self) -> Token {
        if let Some(token) = self.section_end() {
            return token;
        }
        let rest = self.chars(true, |byte| matches!(byte, b'\n' | b'\r' | b';' | b'"' | b'\'' | b']'));

        self.piece(rest, true).unwrap_or_else(|| self.stuck())
    }

    fn section_raw(&mut self) -> Token {
        if let Some(token) = self.section_end() {
            return token;
        }
        match self.run(self.at, |byte| !matches!(byte, b']' | b'\n' | b'\r')) {
            0 => self.stuck(),
            length => self.taken(Kind::Raw, length),
        }
    }

    fn offset(&mut self) -> Token {
        let blanks = self.blanks(self.at);
        if self.byte(self.at + blanks) == b']' {
            self.at += blanks + 1;
            self.state = State::Initial;
            return self.token(Kind::Char(b']'), b"");
        }
        let rest = self.chars(true, |byte| matches!(byte, b'\n' | b'\r' | b';' | b'"' | b'\'' | b']'));

        self.piece(rest, true).unwrap_or_else(|| self.stuck())
    }

    fn fallback(&mut self) -> Token {
        if self.byte(self.at) == b'}' {
            self.pop();
            return self.char();
        }
        let rest = self.chars(true, |byte| matches!(byte, b'\n' | b'\r' | b';' | b'"' | b'\'' | b'}'));

        self.piece(rest, true).unwrap_or_else(|| self.stuck())
    }

    fn value(&mut self) -> Token {
        let byte = self.byte(self.at);
        let (word, kind, value) = self.word();
        let newline = match self.newline(self.at + self.blanks(self.at)) {
            0 => 0,
            newline => self.blanks(self.at) + newline,
        };
        let comment = self.comment();
        let operator = if matches!(byte, b'&' | b'|' | b'^' | b'~' | b'(' | b')' | b'!') {
            1 + self.blanks(self.at + 1)
        } else {
            0
        };
        let rest = self.chars(false, |byte| {
            matches!(
                byte,
                0 | b'='
                    | b' '
                    | b'\t'
                    | b'\n'
                    | b'\r'
                    | b';'
                    | b'&'
                    | b'|'
                    | b'^'
                    | b'~'
                    | b'('
                    | b')'
                    | b'!'
                    | b'"'
                    | b'\''
            )
        });
        let other = [
            self.single_quoted(),
            self.dollar_curly(),
            self.constant(),
            self.number(),
            rest,
            self.opening_quote(),
            self.blanks(self.at),
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        if word > 0 && word >= other.max(newline).max(comment) {
            self.at += word;
            return self.token(kind, value);
        }
        if newline > 0 && newline >= other.max(comment) {
            return self.end_of_line(newline);
        }
        if comment > 0 && comment >= other {
            return self.end_of_line(comment);
        }
        if operator > 0 {
            self.at += operator;
            return self.token(Kind::Char(byte), b"");
        }
        if byte == b'=' {
            self.state = State::Initial;
            return self.token(Kind::EndOfLine, b"");
        }
        if let Some(token) = self.piece(rest, true) {
            return token;
        }
        self.at += 1;
        self.state = State::Initial;

        self.token(Kind::EndOfLine, b"")
    }

    /// A value of `INI_SCANNER_RAW`: the rest of its line up to a comment, without the quotes around it.
    fn raw(&mut self) -> Option<Token> {
        let byte = self.byte(self.at);
        let newline = match self.newline(self.at + self.blanks(self.at)) {
            0 => 0,
            newline => self.blanks(self.at) + newline,
        };
        let comment = self.comment();
        let held = self.run(self.at, |byte| !matches!(byte, 0 | b'\n' | b'\r' | b';'));
        if newline > 0 && newline >= held.max(comment) {
            return Some(self.end_of_line(newline));
        }
        if comment > 0 && comment >= held {
            return Some(self.end_of_line(comment));
        }
        if held == 0 {
            let blanks = self.blanks(self.at);
            if blanks > 0 {
                self.at += blanks;
                return None;
            }
            self.at += 1;
            self.state = State::Initial;
            return Some(self.token(Kind::EndOfLine, b""));
        }
        let start = self.at;
        let mut end = start + held;
        let mut comment_at = None;
        while end < self.text.len() && !matches!(self.text[end], b'\n' | b'\r') {
            match self.text[end] {
                b';' => comment_at = comment_at.or(Some(end)),
                b'"' if byte == b'"' => comment_at = None,
                _ => {}
            }
            end += 1;
        }
        self.at = end;
        let mut value = trimmed(&self.text[start..comment_at.unwrap_or(end)]);
        if value.len() > 1 && value.starts_with(b"\"") && value.ends_with(b"\"") {
            value = &value[1..value.len() - 1];
        }

        Some(self.token(Kind::Raw, value))
    }

    /// What is between two quotes, up to the quote that closes it or the variable it holds.
    fn quotes(&mut self) -> Token {
        if self.byte(self.at) == b'"' {
            self.at += 1;
            self.at += self.blanks(self.at);
            self.pop();
            return self.token(Kind::Char(b'"'), b"");
        }
        let dollar = self.dollar_curly();
        if dollar > 0 {
            self.at += dollar;
            self.push(State::VarName);
            return self.token(Kind::DollarCurly, b"");
        }
        let start = self.at;
        let mut end = start;
        loop {
            let Some(found) = memchr3(b'"', b'$', b'\\', &self.text[end..]) else {
                end = self.text.len();
                break;
            };
            end += found;
            match self.text[end] {
                b'"' => break,
                b'$' if self.byte(end + 1) == b'{' => break,
                b'\\' if end + 1 < self.text.len() => {
                    let closes = self.text[end + 1] == b'"'
                        && (end + 2 >= self.text.len() || matches!(self.text[end + 2], b'\n' | b'\r'));
                    if closes {
                        end += 1;
                        break;
                    }
                    end += 2;
                }
                _ => end += 1,
            }
        }
        self.at = end;
        let text = self.unescaped(&self.text[start..end]);

        self.token(Kind::Quoted, &text)
    }

    /// The text of a quoted string: `\\`, `\$` and `\"` are the second byte, and any other escape is left.
    fn unescaped(&mut self, written: &[u8]) -> Vec<u8> {
        if memchr(b'\\', written).is_none() {
            self.line += lines(written);
            return written.to_vec();
        }
        let mut text = Vec::with_capacity(written.len());
        let mut at = 0;
        while at < written.len() {
            let mut byte = written[at];
            if byte == b'\\' {
                at += 1;
                let Some(&escaped) = written.get(at) else {
                    text.push(b'\\');
                    break;
                };
                if !matches!(escaped, b'"' | b'\\' | b'$') {
                    text.push(b'\\');
                }
                byte = escaped;
            }
            text.push(byte);
            if byte == b'\n' || byte == b'\r' && written.get(at + 1) != Some(&b'\n') {
                self.line += 1;
            }
            at += 1;
        }

        text
    }

    fn var_name(&mut self) -> Token {
        if self.text[self.at..].starts_with(b":-") {
            self.at += 2;
            self.pop();
            self.push(State::Fallback);
            return self.token(Kind::Fallback, b"");
        }
        let byte = self.byte(self.at);
        if byte == b'}' {
            self.pop();
            return self.char();
        }
        if !is_label(byte) {
            return self.stuck();
        }
        if self.text[self.at + 1..].starts_with(b":-") {
            self.at += 2;
            self.pop();
            self.push(State::Fallback);
            return self.token(Kind::Fallback, b"");
        }
        let start = self.at;
        let mut end = start + 1;
        while end < self.text.len() {
            let byte = self.text[end];
            if byte == b':' && self.byte(end + 1) == b'-' || byte != b':' && !(is_label(byte) && byte != b';') {
                break;
            }
            end += 1;
        }
        self.at = end;

        self.token(Kind::VarName, trimmed(&self.text[start..end]))
    }
}

/// How many lines end in the text.
fn lines(text: &[u8]) -> u32 {
    let ends = memchr2_iter(b'\n', b'\r', text).filter(|&at| text[at] == b'\n' || text.get(at + 1) != Some(&b'\n'));

    ends.count() as u32
}

/// Whether a name may hold the byte.
const fn is_label(byte: u8) -> bool {
    !matches!(
        byte,
        0 | b'='
            | b'\n'
            | b'\r'
            | b'\t'
            | b';'
            | b'&'
            | b'|'
            | b'^'
            | b'$'
            | b'~'
            | b'('
            | b')'
            | b'{'
            | b'}'
            | b'!'
            | b'"'
            | b'['
            | b']'
    )
}

/// Whether the byte is a token of its own outside a value.
const fn is_token(byte: u8) -> bool {
    matches!(
        byte,
        b':' | b',' | b'.' | b'[' | b']' | b'"' | b'\'' | b'(' | b')' | b'&' | b'|' | b'^' | b'+'
            ..=b'/' | b'*' | b'=' | b'%' | b'$' | b'!' | b'~' | b'<' | b'>' | b'?' | b'@' | b'{' | b'}'
    )
}

/// The text without the blanks around it and the line ends after it.
fn trimmed(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|&byte| !matches!(byte, b' ' | b'\t')).unwrap_or(text.len());
    let end =
        text.iter().rposition(|&byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r')).map_or(start, |last| last + 1);

    &text[start..end.max(start)]
}

/// A value while the parser reads it, and whether it was written as a number.
struct Read {
    value: Mixed,
    number: bool,
}

/// What the parser says it expected, where PHP's parser says so.
type Expected = &'static str;

struct Parser<'text, 'warn> {
    lexer: Lexer<'text>,
    peeked: Option<Token>,
    mode: Mode,
    warn: &'warn mut dyn FnMut(&str),
}

impl Parser<'_, '_> {
    fn peek(&mut self) -> &Token {
        if self.peeked.is_none() {
            self.peeked = Some(self.lexer.next());
        }

        self.peeked.get_or_insert_with(|| Token { kind: Kind::End, text: Vec::new(), typed: false })
    }

    fn take(&mut self) -> Token {
        self.peeked.take().unwrap_or_else(|| self.lexer.next())
    }

    fn expect(&mut self, kind: Kind, expected: Expected) -> Result<Token, Expected> {
        if self.peek().kind != kind {
            return Err(expected);
        }

        Ok(self.take())
    }

    fn statements(&mut self, built: &mut Built) -> Result<(), Expected> {
        loop {
            match self.peek().kind {
                Kind::End => return Ok(()),
                Kind::EndOfLine => {
                    self.take();
                }
                Kind::Section => {
                    self.take();
                    let name = self.name(false)?;
                    self.expect(Kind::Char(b']'), ", expecting ']'")?;
                    built.start(&name);
                }
                Kind::Label => {
                    let label = self.take();
                    if self.peek().kind == Kind::Char(b'=') {
                        self.take();
                        let value = self.assigned()?;
                        built.entry(&label.text, value);
                    }
                }
                Kind::Offset => {
                    let label = self.take();
                    let offset = self.name(true)?;
                    self.expect(Kind::Char(b']'), ", expecting ']'")?;
                    self.expect(Kind::Char(b'='), ", expecting '='")?;
                    let value = self.assigned()?;
                    built.offset(&label.text, &offset, value);
                }
                _ => return Err(""),
            }
        }
    }

    /// A section's name, or an offset, whose constants are read.
    fn name(&mut self, constants: bool) -> Result<Vec<u8>, Expected> {
        let mut name = Vec::new();
        while let Some(read) = self.item(constants)? {
            name.extend_from_slice(&self.text_of(&read.value));
        }

        Ok(name)
    }

    fn text_of(&mut self, value: &Mixed) -> Vec<u8> {
        text_of(value, &mut *self.warn)
    }

    /// The next piece of a string, if the next token starts one.
    fn item(&mut self, constants: bool) -> Result<Option<Read>, Expected> {
        let kind = self.peek().kind;
        if kind == Kind::DollarCurly {
            self.take();
            return self.variable().map(Some);
        }
        if kind == Kind::Char(b'"') {
            self.take();
            return self.quoted().map(Some);
        }
        if !kind.is_literal() {
            return Ok(None);
        }
        let token = self.take();
        let mut value = Mixed::text(&token.text);
        if constants && kind == Kind::Constant && !token.text.contains(&b':') {
            if let Some(constant) = defined::find(&token.text) {
                value = Mixed::text(&self.text_of(&constant));
            }
        }

        Ok(Some(Read { value, number: kind == Kind::Number }))
    }

    fn quoted(&mut self) -> Result<Read, Expected> {
        let mut text = Vec::new();
        loop {
            match self.peek().kind {
                Kind::Quoted => text.extend_from_slice(&self.take().text),
                Kind::DollarCurly => {
                    self.take();
                    let read = self.variable()?;
                    text.extend_from_slice(&self.text_of(&read.value));
                }
                Kind::Char(b'"') => {
                    self.take();
                    return Ok(Read { value: Mixed::text(&text), number: false });
                }
                _ => return Err(", expecting TC_DOLLAR_CURLY or TC_QUOTED_STRING or '\"'"),
            }
        }
    }

    /// `${name}` or `${name:-fallback}`: a setting, then an environment variable, then the fallback.
    fn variable(&mut self) -> Result<Read, Expected> {
        let name = self.expect(Kind::VarName, ", expecting TC_VARNAME")?.text;
        let fallback = match self.peek().kind {
            Kind::Char(b'}') => None,
            Kind::Fallback => {
                self.take();
                let mut fallback = Vec::new();
                while let Some(read) = self.item(true)? {
                    fallback.extend_from_slice(&self.text_of(&read.value));
                }
                Some(fallback)
            }
            _ => return Err(", expecting TC_FALLBACK or '}'"),
        };
        self.expect(Kind::Char(b'}'), ", expecting '}'")?;
        let found = ini::ini_get(&name).or_else(|| process::getenv(&name));
        let value = found.unwrap_or_else(|| {
            let mut fallback = fallback.unwrap_or_default();
            fallback.truncate(fallback.iter().position(|&byte| byte == 0).unwrap_or(fallback.len()));

            fallback
        });

        Ok(Read { value: Mixed::text(&value), number: false })
    }

    /// What follows a `=`.
    fn assigned(&mut self) -> Result<Mixed, Expected> {
        match self.peek().kind {
            Kind::True | Kind::False | Kind::Null => {
                let token = self.take();
                Ok(match token.kind {
                    _ if !token.typed => Mixed::text(&token.text),
                    Kind::True => Mixed::Bool(true),
                    Kind::False => Mixed::Bool(false),
                    _ => Mixed::Null,
                })
            }
            Kind::EndOfLine => {
                self.take();
                Ok(Mixed::text(b""))
            }
            _ => {
                let read = self.expression()?;
                Ok(self.normalized(read))
            }
        }
    }

    /// `INI_SCANNER_TYPED` gives an int or a float for a value written as a number.
    fn normalized(&self, read: Read) -> Mixed {
        let Mixed::String(text) = &read.value else {
            return read.value;
        };
        if self.mode != Mode::Typed || !read.number || !number::is_numeric(text) {
            return read.value;
        }
        let Some((written, float)) = number::numeric_prefix(text) else {
            return read.value;
        };
        if !float {
            return written.parse().map_or(read.value.clone(), Mixed::Int);
        }

        written.parse().ok().filter(|held: &f64| held.is_finite()).map_or(read.value.clone(), Mixed::Float)
    }

    /// Values joined by `|`, `&` and `^`, which bind alike, from the left.
    fn expression(&mut self) -> Result<Read, Expected> {
        let mut read = self.operand()?;
        while let Kind::Char(operator @ (b'|' | b'&' | b'^')) = self.peek().kind {
            self.take();
            let left = self.int(&read.value);
            let right = self.operand()?;
            let right = self.int(&right.value);
            let answer = match operator {
                b'|' => left | right,
                b'&' => left & right,
                _ => left ^ right,
            };
            read = Read { value: self.answered(answer), number: read.number };
        }

        Ok(read)
    }

    fn operand(&mut self) -> Result<Read, Expected> {
        match self.peek().kind {
            Kind::Char(operator @ (b'~' | b'!')) => {
                self.take();
                let held = self.operand()?;
                let held = self.int(&held.value);
                let answer = if operator == b'~' { !held } else { i32::from(held == 0) };

                Ok(Read { value: self.answered(answer), number: false })
            }
            Kind::Char(b'(') => {
                self.take();
                let read = self.expression()?;
                self.expect(Kind::Char(b')'), ", expecting '^' or '|' or '&' or ')'")?;

                Ok(read)
            }
            _ => {
                let Some(mut read) = self.item(true)? else {
                    return Err("");
                };
                while let Some(more) = self.item(true)? {
                    let mut text = self.text_of(&read.value);
                    text.extend_from_slice(&self.text_of(&more.value));
                    read.value = Mixed::text(&text);
                }

                Ok(read)
            }
        }
    }

    /// The int an operator reads: C's `atoi` of a string.
    fn int(&mut self, value: &Mixed) -> i32 {
        if let Mixed::Int(value) = value {
            return *value as i32;
        }
        let text = self.text_of(value);
        let start = text.iter().position(|&byte| !matches!(byte, b' ' | b'\t'..=b'\r')).unwrap_or(text.len());
        let (negative, digits) = match &text[start..] {
            [b'-', digits @ ..] => (true, digits),
            [b'+', digits @ ..] => (false, digits),
            digits => (false, digits),
        };
        let held = digits
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .fold(0i64, |held, &digit| held.saturating_mul(10).saturating_add(i64::from(digit - b'0')));

        (if negative { -held } else { held }) as i32
    }

    fn answered(&self, answer: i32) -> Mixed {
        if self.mode == Mode::Typed {
            return Mixed::Int(i64::from(answer));
        }

        Mixed::text(answer.to_string().as_bytes())
    }
}
