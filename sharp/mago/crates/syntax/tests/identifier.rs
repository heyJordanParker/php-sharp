use mago_span::Span;
use mago_syntax::cst::identifier::FullyQualifiedIdentifier;
use mago_syntax::cst::identifier::Identifier;

fn identifier(value: &'static [u8]) -> Identifier<'static> {
    Identifier::FullyQualified(FullyQualifiedIdentifier { span: Span::dummy(0, value.len() as u32), value })
}

#[test]
fn last_segment_returns_the_final_namespace_segment() {
    assert_eq!(identifier(b"\\Illuminate\\Database\\Eloquent\\Attributes\\Scope").last_segment(), b"Scope");
    assert_eq!(identifier(b"Foo\\Bar").last_segment(), b"Bar");
    assert_eq!(identifier(b"\\Foo").last_segment(), b"Foo");
}

#[test]
fn last_segment_returns_the_whole_value_when_unqualified() {
    assert_eq!(identifier(b"Scope").last_segment(), b"Scope");
}
