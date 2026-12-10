use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::Position;
use mago_span::Span;

use mago_phpdoc_syntax::cst::r#type::CallableTypeKind;
use mago_phpdoc_syntax::cst::r#type::ReferenceKind;
use mago_phpdoc_syntax::cst::r#type::Type;
use mago_phpdoc_syntax::error::ParseError;
use mago_phpdoc_syntax::parse_type;

fn parse<'arena>(arena: &'arena LocalArena, source: &'arena [u8]) -> Type<'arena> {
    let span = Span::new(FileId::zero(), Position::new(0), Position::new(source.len() as u32));

    match parse_type(arena, source, span) {
        Ok(ty) => ty,
        Err(error) => panic!("failed to parse {:?}: {error:?}", String::from_utf8_lossy(source)),
    }
}

#[test]
fn deeply_nested_type_does_not_overflow() {
    let spawned = std::thread::Builder::new().stack_size(128 * 1024 * 1024).spawn(|| {
        let arena = LocalArena::new();
        let input = "(".repeat(5000);
        let span = Span::new(FileId::zero(), Position::new(0), Position::new(input.len() as u32));

        assert!(
            matches!(parse_type(&arena, input.as_bytes(), span), Err(ParseError::RecursionLimitExceeded(_))),
            "expected RecursionLimitExceeded for deeply nested parentheses"
        );
    });

    let Ok(handle) = spawned else {
        panic!("failed to spawn parser thread");
    };

    if handle.join().is_err() {
        panic!("parser thread aborted (stack overflow)");
    }
}

#[test]
fn parses_int_keyword() {
    let arena = LocalArena::new();
    assert!(matches!(parse(&arena, b"int"), Type::Int(_)));
    assert!(matches!(parse(&arena, b"INT"), Type::Int(_)));
    assert!(matches!(parse(&arena, b"non-empty-string"), Type::NonEmptyString(_)));
}

#[test]
fn parses_reference_fallback() {
    let arena = LocalArena::new();
    let Type::Reference(reference) = parse(&arena, b"\\Foo\\Bar") else { panic!() };
    let ReferenceKind::Identifier(identifier) = reference.kind else { panic!() };
    assert_eq!(identifier.value, b"\\Foo\\Bar");
    assert!(reference.parameters.is_none());
}

#[test]
fn parses_union_and_intersection() {
    let arena = LocalArena::new();
    let Type::Union(union) = parse(&arena, b"int|string") else { panic!() };
    assert!(matches!(union.left, Type::Int(_)));
    assert!(matches!(union.right, Type::String(_)));

    let Type::Intersection(intersection) = parse(&arena, b"A&B") else { panic!() };
    assert!(matches!(intersection.left, Type::Reference(_)));
    assert!(matches!(intersection.right, Type::Reference(_)));
}

#[test]
fn parses_nullable() {
    let arena = LocalArena::new();
    let Type::Nullable(nullable) = parse(&arena, b"?Foo") else { panic!() };
    assert!(matches!(nullable.inner, Type::Reference(_)));
}

#[test]
fn parses_generics() {
    let arena = LocalArena::new();
    let Type::Array(array) = parse(&arena, b"array<int, string>") else { panic!() };
    let Some(parameters) = array.parameters else { panic!() };
    assert_eq!(parameters.entries.len(), 2);
}

#[test]
fn parses_call_site_variance() {
    use mago_phpdoc_syntax::cst::r#type::GenericParameterVariance;

    let arena = LocalArena::new();

    let Type::Reference(reference) = parse(&arena, b"ReflectionClass<covariant T>") else { panic!() };
    let Some(parameters) = &reference.parameters else { panic!("expected generic parameters") };
    let Some(entry) = parameters.entries.iter().next() else { panic!("expected one entry") };
    assert!(matches!(entry.variance, Some(GenericParameterVariance::Covariant(_))));

    let Type::Array(array) = parse(&arena, b"array<covariant K, contravariant V>") else { panic!() };
    let Some(parameters) = &array.parameters else { panic!("expected generic parameters") };
    let entries: Vec<_> = parameters.entries.iter().collect();
    assert!(matches!(entries[0].variance, Some(GenericParameterVariance::Covariant(_))));
    assert!(matches!(entries[1].variance, Some(GenericParameterVariance::Contravariant(_))));

    let Type::Reference(reference) = parse(&arena, b"Foo<covariant>") else { panic!() };
    let Some(parameters) = &reference.parameters else { panic!("expected generic parameters") };
    let Some(entry) = parameters.entries.iter().next() else { panic!("expected one entry") };
    assert!(entry.variance.is_none());
    assert!(matches!(entry.inner, Type::Reference(_)));
}

#[test]
fn parses_shape() {
    let arena = LocalArena::new();
    let Type::Shape(shape) = parse(&arena, b"array{a: int, b?: string}") else { panic!() };
    assert_eq!(shape.fields.len(), 2);
}

#[test]
fn parses_negated_and_posited() {
    let arena = LocalArena::new();
    let Type::Negated(negated) = parse(&arena, b"-1") else { panic!() };
    assert!(matches!(negated.operand, Type::LiteralInt(_)));

    let Type::Posited(posited) = parse(&arena, b"+2") else { panic!() };
    assert!(matches!(posited.operand, Type::LiteralInt(_)));

    let Type::Negated(negated) = parse(&arena, b"-Foo") else { panic!() };
    assert!(matches!(negated.operand, Type::Reference(_)));
}

#[test]
fn parses_int_range() {
    let arena = LocalArena::new();
    assert!(matches!(parse(&arena, b"int<-5, 10>"), Type::IntRange(_)));
    assert!(matches!(parse(&arena, b"int<min, max>"), Type::IntRange(_)));
}

#[test]
fn parses_key_of_and_class_string() {
    let arena = LocalArena::new();
    assert!(matches!(parse(&arena, b"key-of<Foo>"), Type::KeyOf(_)));
    assert!(matches!(parse(&arena, b"class-string"), Type::ClassString(_)));
    assert!(matches!(parse(&arena, b"class-string<Foo>"), Type::ClassString(_)));
}

#[test]
fn parses_single_generic_parameter_with_trailing_comma() {
    let arena = LocalArena::new();
    let Type::ClassString(class_string) = parse(&arena, b"class-string<Foo,>") else { panic!() };
    let Some(parameter) = &class_string.parameter else { panic!("expected a generic parameter") };
    assert!(parameter.entry.comma.is_some());
}

#[test]
fn parses_callable_and_closure() {
    let arena = LocalArena::new();
    let Type::Callable(callable) = parse(&arena, b"callable(int, string): bool") else { panic!() };
    assert_eq!(callable.kind, CallableTypeKind::Callable);

    let Type::Callable(closure) = parse(&arena, b"Closure(): void") else { panic!() };
    assert_eq!(closure.kind, CallableTypeKind::Closure);
}

#[test]
fn parses_conditional() {
    let arena = LocalArena::new();
    assert!(matches!(parse(&arena, b"T is int ? string : float"), Type::Conditional(_)));
    assert!(matches!(parse(&arena, b"T is ?int ? string : float"), Type::Conditional(_)));
    assert!(matches!(parse(&arena, b"T is int|string ? array : bool"), Type::Conditional(_)));
    assert!(matches!(parse(&arena, b"T is array<int, string> ? A : B"), Type::Conditional(_)));
}

#[test]
fn parses_parenthesized_conditional_unconditionally() {
    let arena = LocalArena::new();

    let Type::Parenthesized(wildcard) = parse(&arena, b"($field is IntlCalendar::FIELD_* ? int : false)") else {
        panic!("expected a parenthesized type");
    };
    assert!(matches!(wildcard.inner, Type::Conditional(_)));

    let Type::Parenthesized(simple) = parse(&arena, b"($x is positive-int ? non-empty-array : array)") else {
        panic!("expected a parenthesized type");
    };
    assert!(matches!(simple.inner, Type::Conditional(_)));
}

#[test]
fn does_not_treat_description_starting_with_is_as_conditional() {
    let arena = LocalArena::new();
    assert!(!matches!(parse(&arena, b"boolean is true when foofy"), Type::Conditional(_)));
    assert!(!matches!(parse(&arena, b"bool is null on failure"), Type::Conditional(_)));
    assert!(!matches!(parse(&arena, b"int is the result"), Type::Conditional(_)));
    assert!(!matches!(parse(&arena, b"string is it"), Type::Conditional(_)));
}

#[test]
fn parses_member_reference() {
    let arena = LocalArena::new();
    assert!(matches!(parse(&arena, b"Foo::BAR"), Type::MemberReference(_)));
    assert!(matches!(parse(&arena, b"Foo::*"), Type::MemberReference(_)));
}

#[test]
fn parses_literal_string() {
    let arena = LocalArena::new();
    let Type::LiteralString(literal) = parse(&arena, b"'hello'") else { panic!() };
    assert_eq!(literal.value, b"hello");
}

#[test]
fn does_not_emit_invalid_float_for_dangling_exponent() {
    let arena = LocalArena::new();

    let Type::LiteralFloat(literal) = parse(&arena, b".1") else { panic!("expected .1 to be a float") };
    assert_eq!(*literal.value, 0.1);
    assert_eq!(literal.raw, b".1");

    assert!(matches!(parse(&arena, b".1E"), Type::LiteralFloat(_)));
    assert!(matches!(parse(&arena, b".1e+"), Type::LiteralFloat(_)));
    assert!(matches!(parse(&arena, b"1e"), Type::LiteralInt(_)));
    assert!(matches!(parse(&arena, b"1e+"), Type::LiteralInt(_)));
    assert!(matches!(parse(&arena, b"3.e"), Type::LiteralInt(_)));

    let _ = parse(&arena, b".1E.111.12E1ra");
}

#[test]
fn errors_on_empty() {
    let arena = LocalArena::new();
    let span = Span::new(FileId::zero(), Position::new(0), Position::new(0));
    if parse_type(&arena, b"", span).is_ok() {
        panic!("expected an error for empty input");
    }
}
