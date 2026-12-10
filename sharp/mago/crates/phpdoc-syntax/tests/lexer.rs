use mago_database::file::FileId;
use mago_phpdoc_syntax::token::TokenKind;
use mago_syntax_core::input::Input;

use mago_phpdoc_syntax::lexer::*;

fn test_sample<T>(source: T, expected: Vec<TokenKind>)
where
    T: AsRef<[u8]>,
{
    let bytes = source.as_ref();

    let input = Input::new(FileId::zero(), bytes);
    let mut lexer = DocblockLexer::new(input);
    let mut kinds = Vec::new();
    let mut reconstructed = Vec::new();
    while let Some(token) = lexer.advance() {
        kinds.push(token.kind);
        reconstructed.extend_from_slice(token.value);
    }

    assert_eq!(kinds, expected, "Failed to assert token kinds for input: {:?}", String::from_utf8_lossy(bytes));
    assert_eq!(
        reconstructed,
        bytes,
        "Failed to assert reconstructability for input: {:?}",
        String::from_utf8_lossy(bytes)
    );
}

macro_rules! test {
    ($name:ident, $source:expr, $expected:expr) => {
        #[test]
        fn $name() {
            test_sample($source, $expected);
        }
    };
}

test!(
    lexes_single_line_param,
    b"/** @param int<0, 100>|null $count */",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::LeftAngleBracket,
        TokenKind::LiteralInteger,
        TokenKind::Comma,
        TokenKind::Whitespace,
        TokenKind::LiteralInteger,
        TokenKind::RightAngleBracket,
        TokenKind::Pipe,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker,
    ]
);

test!(
    lexes_multiline_var_shape_absorbing_star,
    "/**\n* @var array{a: int}\n*/",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::LeftBrace,
        TokenKind::Identifier,
        TokenKind::Colon,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::RightBrace,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker,
    ]
);

test!(
    lexes_namespaced_and_hyphenated_identifiers_and_this,
    b"\\Foo\\Bar non-empty-string $this",
    vec![
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ThisVariable,
    ]
);

test!(
    lexes_trailing_hyphen_without_consuming_what_follows,
    b"`foo-` UTF-8",
    vec![TokenKind::Backtick, TokenKind::Identifier, TokenKind::Backtick, TokenKind::Whitespace, TokenKind::Identifier,]
);

test!(
    lexes_nested_assertion_subject,
    b"$value->inner->getProp()->value",
    vec![
        TokenKind::Variable,
        TokenKind::Arrow,
        TokenKind::Identifier,
        TokenKind::Arrow,
        TokenKind::Identifier,
        TokenKind::LeftParenthesis,
        TokenKind::RightParenthesis,
        TokenKind::Arrow,
        TokenKind::Identifier,
    ]
);

test!(
    lexes_signed_numbers_and_arrow_and_other,
    b"@var -1|0|1.5e-3 -> #x",
    vec![
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Minus,
        TokenKind::LiteralInteger,
        TokenKind::Pipe,
        TokenKind::LiteralInteger,
        TokenKind::Pipe,
        TokenKind::LiteralFloat,
        TokenKind::Whitespace,
        TokenKind::Arrow,
        TokenKind::Whitespace,
        TokenKind::Other,
    ]
);

test!(lexes_bare_radix_prefix_as_zero_then_identifier, b"0x", vec![TokenKind::LiteralInteger, TokenKind::Identifier]);

test!(reconstructs_empty, b"", vec![]);

test!(
    reconstructs_simple,
    b"/** @param int $x */",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    reconstructs_multiline,
    b"/**\n * @return void\n */",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    reconstructs_with_asterisks,
    indoc::indoc! {
        r#"/**
        * This is a docblock with various tokens.
        *
        * @param int<0, 100>|null $count This is a parameter description.
        * @return array{a: int} This is a return type description.
        * @throws \Exception This is a throws description.
        */"#
    },
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::LeftAngleBracket,
        TokenKind::LiteralInteger,
        TokenKind::Comma,
        TokenKind::Whitespace,
        TokenKind::LiteralInteger,
        TokenKind::RightAngleBracket,
        TokenKind::Pipe,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::LeftBrace,
        TokenKind::Identifier,
        TokenKind::Colon,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::RightBrace,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    multi_line_comment_crlf_with_multibyte_char,
    indoc::indoc! {
        r#"/**\r\n * blah blah ‰©\r\n */"#
    },
    vec![
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    lex_multi_line_comment_missing_whitespace_after_asterisk,
    indoc::indoc! {
        "/**
        * This is a multi-line comment.
        *It has multiple lines.
        * Each line starts with an asterisk.
        */"
    },
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(smoke_only_horizontal_and_vertical_whitespace, "   \t\t  \x0b\x0c   ", vec![TokenKind::Whitespace]);

test!(smoke_only_newlines, "\n\n\r\n\n\r\r\n", vec![TokenKind::Whitespace]);

test!(
    smoke_chinese,
    "你好世界 @param 整数 $值 描述文本",
    vec![
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::Identifier
    ]
);

test!(
    smoke_emoji,
    "🎉 @return 🚀|🌟 $x 🍕🍔🍟",
    vec![
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Pipe,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::Identifier
    ]
);

test!(
    smoke_invalid_utf8,
    b"\xff\xfe\xfd\xfc foo \x80\x81\x82 bar",
    vec![
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier
    ]
);

test!(smoke_null_and_control_bytes, b"\x00\x01\x02int\x00string\x1f\x7f", vec![TokenKind::Other]);

test!(smoke_operator_soup, b"@@@|||&&&???:::==>><<<-->>->=>", vec![TokenKind::Other]);

test!(
    smoke_bracket_soup,
    b"{{{[[[((( )))]]]}}}<><><>",
    vec![
        TokenKind::LeftBrace,
        TokenKind::LeftBrace,
        TokenKind::LeftBrace,
        TokenKind::LeftBracket,
        TokenKind::LeftBracket,
        TokenKind::LeftBracket,
        TokenKind::LeftParenthesis,
        TokenKind::LeftParenthesis,
        TokenKind::LeftParenthesis,
        TokenKind::Whitespace,
        TokenKind::RightParenthesis,
        TokenKind::RightParenthesis,
        TokenKind::RightParenthesis,
        TokenKind::RightBracket,
        TokenKind::RightBracket,
        TokenKind::RightBracket,
        TokenKind::RightBrace,
        TokenKind::RightBrace,
        TokenKind::RightBrace,
        TokenKind::LeftAngleBracket,
        TokenKind::RightAngleBracket,
        TokenKind::LeftAngleBracket,
        TokenKind::RightAngleBracket,
        TokenKind::LeftAngleBracket,
        TokenKind::RightAngleBracket
    ]
);

test!(
    smoke_leading_trailing_stars,
    b"***array<int>***",
    vec![
        TokenKind::Asterisk,
        TokenKind::Asterisk,
        TokenKind::Asterisk,
        TokenKind::Identifier,
        TokenKind::LeftAngleBracket,
        TokenKind::Identifier,
        TokenKind::RightAngleBracket,
        TokenKind::Asterisk,
        TokenKind::Asterisk,
        TokenKind::Asterisk
    ]
);

test!(
    smoke_multi_asterisk_closing_marker,
    b"**/***/****/",
    vec![TokenKind::ClosingMarker, TokenKind::ClosingMarker, TokenKind::ClosingMarker]
);

test!(smoke_multi_asterisk_closing_marker_single, b"*", vec![TokenKind::Asterisk]);

test!(
    smoke_multi_asterisk_closing_marker_context,
    b"/** @var MockObject&Repository **/",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Ampersand,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    smoke_closing_marker_edges,
    b"*/ foo */ bar */",
    vec![
        TokenKind::ClosingMarker,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    smoke_open_without_close,
    b"/** @param int $x no closing marker here",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier
    ]
);

test!(smoke_empty_docblock, b"/**/", vec![TokenKind::Other, TokenKind::ClosingMarker]);

test!(
    smoke_nested_markers,
    b"/** /** */ */",
    vec![
        TokenKind::OpeningMarker,
        TokenKind::OpeningMarker,
        TokenKind::ClosingMarker,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker
    ]
);

test!(
    smoke_unterminated_single_quote,
    b"'unterminated string spanning the rest of input",
    vec![TokenKind::PartialString]
);

test!(smoke_unterminated_double_quote, b"\"esc \\\" still going to the end", vec![TokenKind::PartialString]);

test!(
    smoke_backslash_soup,
    b"\\\\\\Foo\\\\Bar\\\\ \\ \\1 \\$",
    vec![
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other
    ]
);

test!(
    smoke_dollar_soup,
    b"$$$ $123 $ $this$that $0 $_",
    vec![
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::ThisVariable,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Variable
    ]
);

test!(
    smoke_number_garbage,
    b"---+++...0x0o0b1_2_.3.4e+-e 1.2.3.4",
    vec![
        TokenKind::Minus,
        TokenKind::Minus,
        TokenKind::Minus,
        TokenKind::Plus,
        TokenKind::Plus,
        TokenKind::Plus,
        TokenKind::Ellipsis,
        TokenKind::LiteralInteger,
        TokenKind::Identifier,
        TokenKind::LiteralFloat,
        TokenKind::LiteralFloat,
        TokenKind::Identifier,
        TokenKind::Plus,
        TokenKind::Minus,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::LiteralFloat,
        TokenKind::LiteralFloat,
        TokenKind::LiteralFloat
    ]
);

test!(
    smoke_at_garbage,
    b"@@ @1 @- @ @param@return @a:b:c",
    vec![
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Other,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Colon,
        TokenKind::Identifier
    ]
);

test!(
    smoke_mixed_everything,
    "int|string\t你好 @var $x */ 🎉 ::* <T of object> -1.5e3 array{a:int,'b'?:\"c\"}",
    vec![
        TokenKind::Identifier,
        TokenKind::Pipe,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Tag,
        TokenKind::Whitespace,
        TokenKind::Variable,
        TokenKind::Whitespace,
        TokenKind::ClosingMarker,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::ColonColon,
        TokenKind::Asterisk,
        TokenKind::Whitespace,
        TokenKind::LeftAngleBracket,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::RightAngleBracket,
        TokenKind::Whitespace,
        TokenKind::Minus,
        TokenKind::LiteralFloat,
        TokenKind::Whitespace,
        TokenKind::Identifier,
        TokenKind::LeftBrace,
        TokenKind::Identifier,
        TokenKind::Colon,
        TokenKind::Identifier,
        TokenKind::Comma,
        TokenKind::SingleQuotedString,
        TokenKind::Question,
        TokenKind::Colon,
        TokenKind::DoubleQuotedString,
        TokenKind::RightBrace
    ]
);

test!(
    smoke_high_byte_boundaries,
    b"\xe4\xbd\xa0<\xf0\x9f\x8e\x89>\xc3\x28",
    vec![
        TokenKind::Identifier,
        TokenKind::LeftAngleBracket,
        TokenKind::Identifier,
        TokenKind::RightAngleBracket,
        TokenKind::Identifier,
        TokenKind::LeftParenthesis
    ]
);
