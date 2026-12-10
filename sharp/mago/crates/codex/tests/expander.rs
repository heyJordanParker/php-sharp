#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::TType;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::alias::TAlias;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_word::ascii_lowercase_word;

use mago_allocator::LocalArena;
use mago_codex::ttype::expander::*;

use std::borrow::Cow;
use std::sync::Arc;

use mago_hash::HashSet;

use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;

use mago_names::resolver::NameResolver;

use mago_syntax::parser::parse_file;
use mago_word::WordSet;
use mago_word::word;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::misc::GenericParent;
use mago_codex::populator::populate_codebase;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::array::keyed::TKeyedArray;
use mago_codex::ttype::atomic::array::list::TList;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::callable::TCallableSignature;
use mago_codex::ttype::atomic::callable::parameter::TCallableParameter;
use mago_codex::ttype::atomic::conditional::TConditional;
use mago_codex::ttype::atomic::derived::TDerived;
use mago_codex::ttype::atomic::derived::index_access::TIndexAccess;
use mago_codex::ttype::atomic::derived::key_of::TKeyOf;
use mago_codex::ttype::atomic::derived::value_of::TValueOf;
use mago_codex::ttype::atomic::generic::TGenericParameter;
use mago_codex::ttype::atomic::iterable::TIterable;
use mago_codex::ttype::atomic::object::r#enum::TEnum;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::atomic::reference::TReference;
use mago_codex::ttype::atomic::reference::TReferenceMemberSelector;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeString;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeStringKind;
use mago_codex::ttype::flags::UnionFlags;
use mago_codex::ttype::get_int;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::get_never;
use mago_codex::ttype::get_null;
use mago_codex::ttype::get_string;
use mago_codex::ttype::get_void;

fn create_test_codebase(code: &'static str) -> CodebaseMetadata {
    let file = File::ephemeral(Cow::Borrowed(b"code.php"), Cow::Borrowed(code.as_bytes()));
    let config = mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
        .into_static();
    let database = Database::single(file, config);

    let mut codebase = CodebaseMetadata::new();
    let arena = LocalArena::new();
    for file in database.files() {
        let program = parse_file(&arena, &file);
        assert!(!program.has_errors(), "Parse failed: {:?}", program.errors);
        let resolved_names = NameResolver::new(&arena).resolve(program);
        let program_codebase =
            scan_program(&arena, &file, program, &resolved_names, mago_php_version::PHPVersion::LATEST);

        codebase.extend(program_codebase);
    }

    populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

    codebase
}

fn options_with_self(self_class: &str) -> TypeExpansionOptions {
    TypeExpansionOptions { self_class: Some(ascii_lowercase_word(self_class.as_bytes())), ..Default::default() }
}

fn options_with_static(static_class: &str) -> TypeExpansionOptions {
    TypeExpansionOptions {
        self_class: Some(ascii_lowercase_word(static_class.as_bytes())),
        static_class_type: StaticClassType::Name(ascii_lowercase_word(static_class.as_bytes())),
        ..Default::default()
    }
}

fn options_with_static_object(object: TObject) -> TypeExpansionOptions {
    TypeExpansionOptions {
        self_class: object.get_name(),
        static_class_type: StaticClassType::Object(object),
        ..Default::default()
    }
}

macro_rules! assert_expands_to {
    ($codebase:expr, $input:expr, $expected:expr) => {
        assert_expands_to!($codebase, $input, $expected, &TypeExpansionOptions::default())
    };
    ($codebase:expr, $input:expr, $expected:expr, $options:expr) => {{
        let mut actual = $input.clone();
        expand_union($codebase, &mut actual, $options);
        assert_eq!(
            actual.types.as_ref(),
            $expected.types.as_ref(),
            "Type expansion mismatch.\nInput: {:?}\nExpected: {:?}\nActual: {:?}",
            $input,
            $expected,
            actual
        );
    }};
}

fn make_self_object() -> TUnion {
    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(word("self")))))
}

fn make_static_object() -> TUnion {
    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(word("static")))))
}

fn make_parent_object() -> TUnion {
    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(word("parent")))))
}

fn make_named_object(name: &str) -> TUnion {
    TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(ascii_lowercase_word(name.as_bytes())))))
}

#[test]
fn test_expand_null_type() {
    let codebase = CodebaseMetadata::new();
    let null_type = get_null();
    assert_expands_to!(&codebase, null_type, get_null());
}

#[test]
fn test_expand_void_type() {
    let codebase = CodebaseMetadata::new();
    let void_type = get_void();
    assert_expands_to!(&codebase, void_type, get_void());
}

#[test]
fn test_expand_never_type() {
    let codebase = CodebaseMetadata::new();
    let never_type = get_never();
    assert_expands_to!(&codebase, never_type, get_never());
}

#[test]
fn test_expand_int_type() {
    let codebase = CodebaseMetadata::new();
    let int_type = get_int();
    assert_expands_to!(&codebase, int_type, get_int());
}

#[test]
fn test_expand_mixed_type() {
    let codebase = CodebaseMetadata::new();
    let mixed_type = get_mixed();
    assert_expands_to!(&codebase, mixed_type, get_mixed());
}

#[test]
fn test_expand_keyed_array_with_self_key() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(make_self_object()), Arc::new(get_int())));
    let input = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::Keyed(keyed)) = &actual.types[0]
        && let Some((key, _)) = &keyed.parameters
    {
        assert!(key.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_keyed_array_with_self_value() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(get_string()), Arc::new(make_self_object())));
    let input = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::Keyed(keyed)) = &actual.types[0]
        && let Some((_, value)) = &keyed.parameters
    {
        assert!(value.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_keyed_array_known_items() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    use mago_codex::ttype::atomic::array::key::ArrayKey;
    use std::collections::BTreeMap;

    let mut keyed = TKeyedArray::new();
    let mut known_items = BTreeMap::new();
    known_items.insert(ArrayKey::String(word("key")), (false, make_self_object()));
    keyed.known_items = Some(known_items);
    let input = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::Keyed(keyed)) = &actual.types[0]
        && let Some(items) = &keyed.known_items
    {
        let (_, item_type) = items.get(&ArrayKey::String(word("key"))).unwrap();
        assert!(item_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_list_with_self_element() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let list = TList::new(Arc::new(make_self_object()));
    let input = TUnion::from_atomic(TAtomic::Array(TArray::List(list)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::List(list)) = &actual.types[0] {
        assert!(list.element_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_list_known_elements() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    use std::collections::BTreeMap;

    let mut list = TList::new(Arc::new(get_mixed()));
    let mut known_elements = BTreeMap::new();
    known_elements.insert(0, (false, make_self_object()));
    list.known_elements = Some(known_elements);
    let input = TUnion::from_atomic(TAtomic::Array(TArray::List(list)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::List(list)) = &actual.types[0]
        && let Some(elements) = &list.known_elements
    {
        let (_, element_type) = elements.get(&0).unwrap();
        assert!(element_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_nested_array() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let inner_list = TList::new(Arc::new(make_self_object()));
    let inner_array = TUnion::from_atomic(TAtomic::Array(TArray::List(inner_list)));

    let mut outer = TKeyedArray::new();
    outer.parameters = Some((Arc::new(make_self_object()), Arc::new(inner_array)));
    let input = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(outer)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::Keyed(keyed)) = &actual.types[0]
        && let Some((key, value)) = &keyed.parameters
    {
        assert!(key.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
        if let TAtomic::Array(TArray::List(inner)) = &value.types[0] {
            assert!(inner.element_type.types.iter().any(|t| {
                if let TAtomic::Object(TObject::Named(named)) = t {
                    named.name == ascii_lowercase_word(b"foo")
                } else {
                    false
                }
            }));
        }
    }
}

#[test]
fn test_expand_empty_array() {
    let codebase = CodebaseMetadata::new();
    let keyed = TKeyedArray::new();
    let input = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed.clone())));
    let expected = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));
    assert_expands_to!(&codebase, input, expected);
}

#[test]
fn test_expand_non_empty_list() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut list = TList::new(Arc::new(make_self_object()));
    list.non_empty = true;
    let input = TUnion::from_atomic(TAtomic::Array(TArray::List(list)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::List(list)) = &actual.types[0] {
        assert!(list.non_empty);
        assert!(list.element_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_self_to_class_name() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_self_object();
    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t { named.name == ascii_lowercase_word(b"foo") } else { false }
    }));
}

#[test]
fn test_expand_static_to_class_name() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_static_object();
    let options = options_with_static("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t { named.name == ascii_lowercase_word(b"foo") } else { false }
    }));
}

#[test]
fn test_expand_static_with_object_type() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_static_object();
    let static_obj = TObject::Named(TNamedObject::new(ascii_lowercase_word(b"foo")));
    let options = options_with_static_object(static_obj);
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t {
            named.name == ascii_lowercase_word(b"foo") && named.is_static && !named.is_this
        } else {
            false
        }
    }));
}

#[test]
fn test_expand_static_replaces_defaulted_type_parameters_with_receiver_parameters() {
    let code = "<?php
        /**
         * @template TKey of array-key
         * @template TValue
         */
        final class Collection {}
    ";
    let codebase = create_test_codebase(code);

    let mut input = TNamedObject::new_static(ascii_lowercase_word(b"collection"));
    let mut default_key = mago_codex::ttype::get_arraykey();
    default_key.set_from_template_default(true);
    let mut default_value = mago_codex::ttype::get_mixed();
    default_value.set_from_template_default(true);
    input.type_parameters = Some(vec![default_key, default_value]);

    let receiver = TNamedObject::new_with_type_parameters(
        ascii_lowercase_word(b"collection"),
        Some(vec![mago_codex::ttype::get_int(), mago_codex::ttype::get_string()]),
    );
    let options = options_with_static_object(TObject::Named(receiver));
    let mut actual = TUnion::from_atomic(TAtomic::Object(TObject::Named(input)));
    expand_union(&codebase, &mut actual, &options);

    let TAtomic::Object(TObject::Named(actual)) = &actual.types[0] else {
        panic!("expected a named object");
    };
    let parameters = actual.type_parameters.as_ref().expect("expected type parameters");
    assert_eq!(parameters, &[mago_codex::ttype::get_int(), mago_codex::ttype::get_string()]);
}

#[test]
fn test_expand_static_with_enum_type() {
    let code = "<?php enum Status { case Active; case Inactive; }";
    let codebase = create_test_codebase(code);

    let input = make_static_object();
    let static_enum = TObject::Enum(TEnum::new(ascii_lowercase_word(b"status")));
    let options = options_with_static_object(static_enum);
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Object(TObject::Enum(_)))));
}

#[test]
fn test_expand_parent_to_parent_class() {
    let code = "<?php
        class BaseClass {}
        class ChildClass extends BaseClass {}
    ";
    let codebase = create_test_codebase(code);

    let input = make_parent_object();
    let options = options_with_self("ChildClass");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t {
            named.name == ascii_lowercase_word(b"baseclass")
        } else {
            false
        }
    }));
}

#[test]
fn test_expand_parent_without_parent_class() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_parent_object();
    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t { named.name == word("parent") } else { false }
    }));
}

#[test]
fn test_expand_this_variable() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new_this(word("$this")))));
    let options = options_with_static("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t { named.name == ascii_lowercase_word(b"foo") } else { false }
    }));
}

#[test]
fn test_expand_this_with_final_function() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_static_object();
    let options = TypeExpansionOptions {
        self_class: Some(ascii_lowercase_word(b"foo")),
        static_class_type: StaticClassType::Name(ascii_lowercase_word(b"foo")),
        function_is_final: true,
        ..Default::default()
    };
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t {
            named.name == ascii_lowercase_word(b"foo") && !named.is_this
        } else {
            false
        }
    }));
}

#[test]
fn test_expand_static_to_generic_receiver() {
    let codebase = create_test_codebase("<?php class Base {}");
    let base = ascii_lowercase_word(b"base");
    let parameter = TGenericParameter::new(
        word("T"),
        Arc::new(TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new(base))))),
        GenericParent::ClassLike(word("Consumer")),
    );
    let mut actual = TUnion::from_atomic(TAtomic::Object(TObject::Named(TNamedObject::new_static(base))));

    expand_union(
        &codebase,
        &mut actual,
        &TypeExpansionOptions {
            self_class: Some(base),
            static_class_type: StaticClassType::Generic(parameter.clone()),
            ..Default::default()
        },
    );

    assert_eq!(actual, TUnion::from_atomic(TAtomic::GenericParameter(parameter)));
}

#[test]
fn test_expand_object_with_type_parameters() {
    let code = "<?php class Container {}";
    let codebase = create_test_codebase(code);

    let named =
        TNamedObject::new_with_type_parameters(ascii_lowercase_word(b"container"), Some(vec![make_self_object()]));
    let input = TUnion::from_atomic(TAtomic::Object(TObject::Named(named)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Object(TObject::Named(named)) = &actual.types[0]
        && let Some(params) = &named.type_parameters
    {
        assert!(params[0].types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_object_marks_omitted_type_params_as_unspecified() {
    let code = "<?php
        /** @template T */
        class Container {}
    ";
    let codebase = create_test_codebase(code);

    let named = TNamedObject::new(ascii_lowercase_word(b"container"));
    let input = TUnion::from_atomic(TAtomic::Object(TObject::Named(named)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    let TAtomic::Object(TObject::Named(named)) = &actual.types[0] else {
        panic!("Expected a named object");
    };
    let parameter = &named.type_parameters.as_ref().expect("Expected a filled type parameter")[0];

    assert!(parameter.is_mixed());
    assert!(parameter.from_unspecified_template());
    assert!(!parameter.from_template_default());
}

#[test]
fn test_expand_object_keeps_declared_template_defaults_concrete() {
    let code = "<?php
        /** @template T = string */
        class Container {}
    ";
    let codebase = create_test_codebase(code);

    let named = TNamedObject::new(ascii_lowercase_word(b"container"));
    let input = TUnion::from_atomic(TAtomic::Object(TObject::Named(named)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    let TAtomic::Object(TObject::Named(named)) = &actual.types[0] else {
        panic!("Expected a named object");
    };
    let parameter = &named.type_parameters.as_ref().expect("Expected a filled type parameter")[0];

    assert!(parameter.is_string());
    assert!(parameter.from_template_default());
    assert!(!parameter.from_unspecified_template());
}

#[test]
fn a_receiver_without_type_arguments_specializes_each_template_to_its_default_or_else_its_bound() {
    let code = "<?php
        /**
         * @template TItem of object
         * @template TLabel of string = 'pivot'
         */
        class Container {}
    ";
    let codebase = create_test_codebase(code);
    let container = codebase.get_class_like(word("container")).expect("Container is scanned");
    let specialized = |template: &str| {
        mago_codex::ttype::get_specialized_template_type(&codebase, word(template), container.name, container, None)
            .expect("Container declares the template")
    };

    let label = specialized("TLabel");
    assert_eq!(label.get_single_literal_string_value(), Some(&b"pivot"[..]));
    assert!(label.from_template_default());

    let item = specialized("TItem");
    assert!(item.is_objecty());
    assert!(item.from_unspecified_template());
}

#[test]
fn test_expand_object_intersection_from_static() {
    let code = "<?php
        interface Stringable {}
        class Foo implements Stringable {}
    ";
    let codebase = create_test_codebase(code);

    let input = make_static_object();

    let mut static_named = TNamedObject::new(ascii_lowercase_word(b"foo"));
    static_named.intersection_types =
        Some(vec![TAtomic::Object(TObject::Named(TNamedObject::new(ascii_lowercase_word(b"stringable"))))]);
    let static_obj = TObject::Named(static_named);
    let options = options_with_static_object(static_obj);

    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Object(TObject::Named(named)) = &actual.types[0] {
        assert!(named.intersection_types.is_some());
    }
}

#[test]
fn test_expand_self_without_self_class_option() {
    let codebase = CodebaseMetadata::new();

    let input = make_self_object();
    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(
        actual.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t { named.name == word("self") } else { false }
        })
    );
}

#[test]
fn test_expand_callable_return_type() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let sig = TCallableSignature::new(false, false).with_return_type(Some(Arc::new(make_self_object())));
    let input = TUnion::from_atomic(TAtomic::Callable(TCallable::Signature(sig)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Callable(TCallable::Signature(sig)) = &actual.types[0]
        && let Some(ret) = sig.get_return_type()
    {
        assert!(ret.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_callable_parameter_types() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let param = TCallableParameter::new(Some(Arc::new(make_self_object())), false, false, false);
    let sig = TCallableSignature::new(false, false).with_parameters(vec![param]);
    let input = TUnion::from_atomic(TAtomic::Callable(TCallable::Signature(sig)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Callable(TCallable::Signature(sig)) = &actual.types[0]
        && let Some(param) = sig.get_parameters().first()
        && let Some(param_type) = param.get_type_signature()
    {
        assert!(param_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_callable_alias_to_function() {
    let code = "<?php
        function myFunc(): int { return 1; }
    ";
    let codebase = create_test_codebase(code);

    let alias = TCallable::Alias(FunctionLikeIdentifier::Function(ascii_lowercase_word(b"myfunc")));
    let input = TUnion::from_atomic(TAtomic::Callable(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Callable(TCallable::Signature(_)))));
}

#[test]
fn test_expand_callable_alias_to_method() {
    let code = "<?php
        class Foo {
            public function bar(): int { return 1; }
        }
    ";
    let codebase = create_test_codebase(code);

    let alias =
        TCallable::Alias(FunctionLikeIdentifier::Method(ascii_lowercase_word(b"foo"), ascii_lowercase_word(b"bar")));
    let input = TUnion::from_atomic(TAtomic::Callable(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Callable(TCallable::Signature(_)))));
}

#[test]
fn test_expand_callable_alias_unknown() {
    let codebase = CodebaseMetadata::new();

    let alias = TCallable::Alias(FunctionLikeIdentifier::Function(word("nonexistent")));
    let input = TUnion::from_atomic(TAtomic::Callable(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Callable(TCallable::Alias(_)))));
}

#[test]
fn test_expand_closure_signature() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let sig = TCallableSignature::new(false, true).with_return_type(Some(Arc::new(make_self_object())));
    let input = TUnion::from_atomic(TAtomic::Callable(TCallable::Signature(sig)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Callable(TCallable::Signature(sig)) = &actual.types[0]
        && let Some(ret) = sig.get_return_type()
    {
        assert!(ret.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_generic_parameter_constraint() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let generic = TGenericParameter::new(
        word("T"),
        Arc::new(make_self_object()),
        GenericParent::ClassLike(ascii_lowercase_word(b"foo")),
    );
    let input = TUnion::from_atomic(TAtomic::GenericParameter(generic));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::GenericParameter(param) = &actual.types[0] {
        assert!(param.constraint.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_nested_generic_constraint() {
    let code = "<?php class Foo {} class Bar {}";
    let codebase = create_test_codebase(code);

    let container =
        TNamedObject::new_with_type_parameters(ascii_lowercase_word(b"container"), Some(vec![make_self_object()]));
    let constraint = TUnion::from_atomic(TAtomic::Object(TObject::Named(container)));

    let generic =
        TGenericParameter::new(word("T"), Arc::new(constraint), GenericParent::ClassLike(ascii_lowercase_word(b"bar")));
    let input = TUnion::from_atomic(TAtomic::GenericParameter(generic));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::GenericParameter(param) = &actual.types[0]
        && let TAtomic::Object(TObject::Named(named)) = &param.constraint.types[0]
        && let Some(params) = &named.type_parameters
    {
        assert!(params[0].types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_generic_with_intersection() {
    let code = "<?php
        interface Stringable {}
        class Foo {}
    ";
    let codebase = create_test_codebase(code);

    let mut generic = TGenericParameter::new(
        word("T"),
        Arc::new(make_self_object()),
        GenericParent::ClassLike(ascii_lowercase_word(b"foo")),
    );
    generic.intersection_types =
        Some(vec![TAtomic::Object(TObject::Named(TNamedObject::new(ascii_lowercase_word(b"stringable"))))]);
    let input = TUnion::from_atomic(TAtomic::GenericParameter(generic));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::GenericParameter(param) = &actual.types[0] {
        assert!(param.intersection_types.is_some());
        assert!(param.constraint.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_class_string_of_self() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let constraint = TAtomic::Object(TObject::Named(TNamedObject::new(word("self"))));
    let class_string = TClassLikeString::of_type(TClassLikeStringKind::Class, constraint);
    let input = TUnion::from_atomic(TAtomic::Scalar(TScalar::ClassLikeString(class_string)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::OfType { constraint, .. })) = &actual.types[0]
        && let TAtomic::Object(TObject::Named(named)) = constraint.get_single()
    {
        assert_eq!(named.name, ascii_lowercase_word(b"foo"));
    }
}

#[test]
fn test_expand_class_string_of_static() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let constraint = TAtomic::Object(TObject::Named(TNamedObject::new(word("static"))));
    let class_string = TClassLikeString::of_type(TClassLikeStringKind::Class, constraint);
    let input = TUnion::from_atomic(TAtomic::Scalar(TScalar::ClassLikeString(class_string)));

    let options = options_with_static("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::OfType { constraint, .. })) = &actual.types[0]
        && let TAtomic::Object(TObject::Named(named)) = constraint.get_single()
    {
        assert_eq!(named.name, ascii_lowercase_word(b"foo"));
    }
}

#[test]
fn test_expand_interface_string_of_type() {
    let code = "<?php interface MyInterface {}";
    let codebase = create_test_codebase(code);

    let constraint = TAtomic::Object(TObject::Named(TNamedObject::new(word("self"))));
    let class_string = TClassLikeString::of_type(TClassLikeStringKind::Interface, constraint);
    let input = TUnion::from_atomic(TAtomic::Scalar(TScalar::ClassLikeString(class_string)));

    let options = options_with_self("MyInterface");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Scalar(TScalar::ClassLikeString(TClassLikeString::OfType { kind, constraint })) = &actual.types[0] {
        assert!(matches!(kind, TClassLikeStringKind::Interface));
        if let TAtomic::Object(TObject::Named(named)) = constraint.get_single() {
            assert_eq!(named.name, ascii_lowercase_word(b"myinterface"));
        }
    }
}

#[test]
fn test_expand_member_reference_wildcard_constants() {
    let code = "<?php
        class Foo {
            public const A = 1;
            public const B = 2;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference = TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::Wildcard);
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_member_reference_wildcard_enum_cases() {
    let code = "<?php
        enum Status {
            case Active;
            case Inactive;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference = TReference::new_member(ascii_lowercase_word(b"status"), TReferenceMemberSelector::Wildcard);
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 1);
    assert!(matches!(
        &actual.types[0],
        TAtomic::Object(TObject::Enum(TEnum { name, case: None })) if name.as_bytes().eq_ignore_ascii_case(b"Status")
    ));
}

#[test]
fn test_expand_member_reference_wildcard_enum_cases_and_constants() {
    let code = "<?php
        enum Status {
            case Active;
            case Inactive;
            public const VALUE = 1;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference = TReference::new_member(ascii_lowercase_word(b"status"), TReferenceMemberSelector::Wildcard);
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 2);
    assert!(actual.types.iter().any(|t| matches!(
        t,
        TAtomic::Object(TObject::Enum(TEnum { name, case: None })) if name.as_bytes().eq_ignore_ascii_case(b"Status")
    )));
    assert!(actual.types.iter().any(|t| t.get_literal_int_value() == Some(1)));
}

#[test]
fn test_expand_member_reference_starts_with() {
    let code = "<?php
        class Foo {
            public const STATUS_ACTIVE = 1;
            public const STATUS_INACTIVE = 2;
            public const OTHER = 3;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::StartsWith(word("STATUS_")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_member_reference_ends_with() {
    let code = "<?php
        class Foo {
            public const READ_ERROR = 1;
            public const WRITE_ERROR = 2;
            public const SUCCESS = 0;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::EndsWith(word("_ERROR")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_member_reference_identifier_constant() {
    let code = "<?php
        class Foo {
            public const BAR = 42;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::Identifier(word("BAR")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 1);
}

#[test]
fn test_expand_member_reference_identifier_enum_case() {
    let code = "<?php
        enum Status {
            case Active;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"status"), TReferenceMemberSelector::Identifier(word("Active")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 1);
    assert!(matches!(&actual.types[0], TAtomic::Object(TObject::Enum(_))));
}

#[test]
fn test_expand_member_reference_unknown_class() {
    let codebase = CodebaseMetadata::new();

    let reference = TReference::new_member(word("NonExistent"), TReferenceMemberSelector::Identifier(word("FOO")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Mixed(_))));
}

#[test]
fn test_expand_member_reference_unknown_member() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::Identifier(word("NONEXISTENT")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Mixed(_))));
}

#[test]
fn test_expand_member_reference_constant_with_inferred_type() {
    let code = r#"<?php
        class Foo {
            public const VALUE = "hello";
        }
    "#;
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::Identifier(word("VALUE")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 1);
}

#[test]
fn test_expand_member_reference_constant_with_type_metadata() {
    let code = "<?php
        class Foo {
            /** @var int */
            public const VALUE = 42;
        }
    ";
    let codebase = create_test_codebase(code);

    let reference =
        TReference::new_member(ascii_lowercase_word(b"foo"), TReferenceMemberSelector::Identifier(word("VALUE")));
    let input = TUnion::from_atomic(TAtomic::Reference(reference));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert_eq!(actual.types.len(), 1);
}

#[test]
fn test_expand_conditional_both_branches() {
    let code = "<?php class Foo {} class Bar {}";
    let codebase = create_test_codebase(code);

    let conditional = TConditional::new(
        Arc::new(get_mixed()),
        Arc::new(get_string()),
        Arc::new(make_self_object()),
        Arc::new(make_self_object()),
        false,
    );
    let input = TUnion::from_atomic(TAtomic::Conditional(conditional));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.iter().any(|t| {
        if let TAtomic::Object(TObject::Named(named)) = t { named.name == ascii_lowercase_word(b"foo") } else { false }
    }));
}

#[test]
fn test_expand_conditional_with_self_in_then() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let conditional = TConditional::new(
        Arc::new(get_mixed()),
        Arc::new(get_string()),
        Arc::new(make_self_object()),
        Arc::new(get_int()),
        false,
    );
    let input = TUnion::from_atomic(TAtomic::Conditional(conditional));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_conditional_with_self_in_otherwise() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let conditional = TConditional::new(
        Arc::new(get_mixed()),
        Arc::new(get_string()),
        Arc::new(get_int()),
        Arc::new(make_self_object()),
        false,
    );
    let input = TUnion::from_atomic(TAtomic::Conditional(conditional));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_simple_alias() {
    let code = "<?php
        class Foo {
            /** @phpstan-type MyInt = int */
        }
    ";
    let codebase = create_test_codebase(code);

    let alias = TAlias::new(ascii_lowercase_word(b"foo"), word("MyInt"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_nested_alias() {
    let code = "<?php
        class Foo {
            /** @phpstan-type Inner = int */
            /** @phpstan-type Outer = Inner */
        }
    ";
    let codebase = create_test_codebase(code);

    let alias = TAlias::new(ascii_lowercase_word(b"foo"), word("Outer"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_alias_cycle_detection() {
    let code = "<?php
        /** @phpstan-type SelfRef = int|array<int, SelfRef> */
        class Foo {}
    ";
    let codebase = create_test_codebase(code);

    let alias = TAlias::new(ascii_lowercase_word(b"foo"), word("SelfRef"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_alias_unknown() {
    let codebase = CodebaseMetadata::new();

    let alias = TAlias::new(word("NonExistent"), word("Unknown"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(|t| matches!(t, TAtomic::Alias(_))));
}

#[test]
fn test_expand_alias_direct_self_reference() {
    let code = "<?php
        /** @psalm-type SelfAlias = SelfAlias */
        class Foo {}
    ";
    let codebase = create_test_codebase(code);

    let alias = TAlias::new(ascii_lowercase_word(b"foo"), word("SelfAlias"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let options = TypeExpansionOptions::default();
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_alias_with_self_inside() {
    let code = "<?php
        class Foo {
            /** @phpstan-type MySelf = self */
        }
    ";
    let codebase = create_test_codebase(code);

    let alias = TAlias::new(ascii_lowercase_word(b"foo"), word("MySelf"));
    let input = TUnion::from_atomic(TAtomic::Alias(alias));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_key_of_array() {
    let codebase = CodebaseMetadata::new();

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(get_string()), Arc::new(get_int())));
    let array_type = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let key_of = TKeyOf::new(Arc::new(array_type));
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::KeyOf(key_of)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(TAtomic::is_string));
}

#[test]
fn test_expand_key_of_with_self() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(make_self_object()), Arc::new(get_int())));
    let array_type = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let key_of = TKeyOf::new(Arc::new(array_type));
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::KeyOf(key_of)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_keeps_a_derived_type_over_a_type_parameter_only_when_asked() {
    let codebase = CodebaseMetadata::new();

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(get_string()), Arc::new(get_int())));
    let constraint = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));
    let generic = TGenericParameter::new(
        word("T"),
        Arc::new(constraint),
        GenericParent::FunctionLike((ascii_lowercase_word(b"keys"), ascii_lowercase_word(b"nested"))),
    );
    let key_of = TKeyOf::new(Arc::new(TUnion::from_atomic(TAtomic::GenericParameter(generic))));
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::KeyOf(key_of)));

    let mut evaluated = input.clone();
    expand_union(&codebase, &mut evaluated, &TypeExpansionOptions::default());
    assert_eq!(evaluated.get_id(), word("string"));

    let mut kept = input.clone();
    expand_union(
        &codebase,
        &mut kept,
        &TypeExpansionOptions { keep_generic_derived_types: true, ..Default::default() },
    );
    assert_eq!(kept, input);
}

#[test]
fn test_expand_value_of_array() {
    let codebase = CodebaseMetadata::new();

    let mut keyed = TKeyedArray::new();
    keyed.parameters = Some((Arc::new(get_string()), Arc::new(get_int())));
    let array_type = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    let value_of = TValueOf::new(Arc::new(array_type));
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::ValueOf(value_of)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(actual.types.iter().any(TAtomic::is_int));
}

#[test]
fn test_expand_value_of_enum() {
    let code = "<?php
        enum Status: string {
            case Active = 'active';
            case Inactive = 'inactive';
        }
    ";
    let codebase = create_test_codebase(code);

    let enum_type = TUnion::from_atomic(TAtomic::Object(TObject::Enum(TEnum::new(ascii_lowercase_word(b"status")))));

    let value_of = TValueOf::new(Arc::new(enum_type));
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::ValueOf(value_of)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_index_access() {
    let codebase = CodebaseMetadata::new();

    use mago_codex::ttype::atomic::array::key::ArrayKey;
    use std::collections::BTreeMap;

    let mut keyed = TKeyedArray::new();
    let mut known_items = BTreeMap::new();
    known_items.insert(ArrayKey::String(word("key")), (false, get_int()));
    keyed.known_items = Some(known_items);
    let array_type = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    use mago_codex::ttype::get_literal_string;
    let index_type = get_literal_string(word("key"));

    let index_access = TIndexAccess::new(array_type, index_type);
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::IndexAccess(index_access)));

    let mut actual = input;
    expand_union(&codebase, &mut actual, &TypeExpansionOptions::default());

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_index_access_with_self() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    use mago_codex::ttype::atomic::array::key::ArrayKey;
    use std::collections::BTreeMap;

    let mut keyed = TKeyedArray::new();
    let mut known_items = BTreeMap::new();
    known_items.insert(ArrayKey::String(word("key")), (false, make_self_object()));
    keyed.known_items = Some(known_items);
    let array_type = TUnion::from_atomic(TAtomic::Array(TArray::Keyed(keyed)));

    use mago_codex::ttype::get_literal_string;
    let index_type = get_literal_string(word("key"));

    let index_access = TIndexAccess::new(array_type, index_type);
    let input = TUnion::from_atomic(TAtomic::Derived(TDerived::IndexAccess(index_access)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(!actual.types.is_empty());
}

#[test]
fn test_expand_iterable_key_type() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let iterable = TIterable::new(Arc::new(make_self_object()), Arc::new(get_int()));
    let input = TUnion::from_atomic(TAtomic::Iterable(iterable));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Iterable(iter) = &actual.types[0] {
        assert!(iter.get_key_type().types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_iterable_value_type() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let iterable = TIterable::new(Arc::new(get_int()), Arc::new(make_self_object()));
    let input = TUnion::from_atomic(TAtomic::Iterable(iterable));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Iterable(iter) = &actual.types[0] {
        assert!(iter.get_value_type().types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_get_signature_of_function() {
    let code = r#"<?php
        function myFunc(int $a): string { return ""; }
    "#;
    let codebase = create_test_codebase(code);

    let id = FunctionLikeIdentifier::Function(ascii_lowercase_word(b"myfunc"));

    let sig = get_signature_of_function_like_identifier(&id, &codebase);
    assert!(sig.is_some());

    let sig = sig.unwrap();
    assert_eq!(sig.get_parameters().len(), 1);
    assert!(sig.get_return_type().is_some());
}

#[test]
fn test_get_signature_of_method() {
    let code = "<?php
        class Foo {
            public function bar(string $s): int { return 0; }
        }
    ";
    let codebase = create_test_codebase(code);

    let id = FunctionLikeIdentifier::Method(ascii_lowercase_word(b"foo"), ascii_lowercase_word(b"bar"));

    let sig = get_signature_of_function_like_identifier(&id, &codebase);
    assert!(sig.is_some());

    let sig = sig.unwrap();
    assert_eq!(sig.get_parameters().len(), 1);
}

#[test]
fn test_get_signature_of_closure() {
    let codebase = CodebaseMetadata::new();

    let id = FunctionLikeIdentifier::Closure(word(b"{closure:test.php:1:1}"));
    let sig = get_signature_of_function_like_identifier(&id, &codebase);

    assert!(sig.is_none());
}

#[test]
fn test_get_atomic_of_function() {
    let code = "<?php
        function myFunc(): void {}
    ";
    let codebase = create_test_codebase(code);

    let id = FunctionLikeIdentifier::Function(ascii_lowercase_word(b"myfunc"));

    let atomic = get_atomic_of_function_like_identifier(&id, &codebase);
    assert!(atomic.is_some());
    assert!(matches!(atomic.unwrap(), TAtomic::Callable(TCallable::Signature(_))));
}

#[test]
fn test_get_signature_with_parameters() {
    let code = "<?php
        function multiParam(int $a, string $b, ?float $c = null): bool { return true; }
    ";
    let codebase = create_test_codebase(code);

    let id = FunctionLikeIdentifier::Function(ascii_lowercase_word(b"multiparam"));

    let sig = get_signature_of_function_like_identifier(&id, &codebase);
    assert!(sig.is_some());

    let sig = sig.unwrap();
    assert_eq!(sig.get_parameters().len(), 3);

    let third_param = &sig.get_parameters()[2];
    assert!(third_param.has_default());
}

#[test]
fn test_expand_preserves_by_reference_flag() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut input = make_self_object();
    input.flags.insert(UnionFlags::BY_REFERENCE);

    let options = options_with_self("Foo");
    let mut actual = input.clone();
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.flags.contains(UnionFlags::BY_REFERENCE));
}

#[test]
fn test_expand_preserves_possibly_undefined_flag() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let mut input = make_self_object();
    input.flags.insert(UnionFlags::POSSIBLY_UNDEFINED);

    let options = options_with_self("Foo");
    let mut actual = input.clone();
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.flags.contains(UnionFlags::POSSIBLY_UNDEFINED));
}

#[test]
fn test_expand_multiple_self_in_union() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = TUnion::from_vec(vec![
        TAtomic::Object(TObject::Named(TNamedObject::new(word("self")))),
        TAtomic::Object(TObject::Named(TNamedObject::new(word("self")))),
    ]);

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(actual.types.len() <= 2);
}

#[test]
fn test_expand_deeply_nested_types() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let inner = TList::new(Arc::new(make_self_object()));
    let middle = TList::new(Arc::new(TUnion::from_atomic(TAtomic::Array(TArray::List(inner)))));
    let outer = TList::new(Arc::new(TUnion::from_atomic(TAtomic::Array(TArray::List(middle)))));
    let input = TUnion::from_atomic(TAtomic::Array(TArray::List(outer)));

    let options = options_with_self("Foo");
    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Array(TArray::List(outer)) = &actual.types[0]
        && let TAtomic::Array(TArray::List(middle)) = &outer.element_type.types[0]
        && let TAtomic::Array(TArray::List(inner)) = &middle.element_type.types[0]
    {
        assert!(inner.element_type.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
    }
}

#[test]
fn test_expand_with_all_options_disabled() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_self_object();
    let options = TypeExpansionOptions {
        self_class: None,
        static_class_type: StaticClassType::None,
        function_is_final: false,
        allow_mixin_static_rebind: false,
        keep_generic_derived_types: false,
    };

    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    assert!(
        actual.types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t { named.name == word("self") } else { false }
        })
    );
}

#[test]
fn test_expand_already_expanded_type() {
    let code = "<?php class Foo {}";
    let codebase = create_test_codebase(code);

    let input = make_named_object("Foo");
    let options = options_with_self("Foo");

    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    let mut actual2 = actual.clone();
    expand_union(&codebase, &mut actual2, &options);

    assert_eq!(actual.types.as_ref(), actual2.types.as_ref());
}

#[test]
fn test_expand_complex_generic_class() {
    let code = "<?php
        /**
         * @template T
         * @template U
         */
        class Container {}
    ";
    let codebase = create_test_codebase(code);

    let named = TNamedObject::new_with_type_parameters(
        ascii_lowercase_word(b"container"),
        Some(vec![make_self_object(), make_static_object()]),
    );
    let input = TUnion::from_atomic(TAtomic::Object(TObject::Named(named)));

    let options = TypeExpansionOptions {
        self_class: Some(ascii_lowercase_word(b"foo")),
        static_class_type: StaticClassType::Name(ascii_lowercase_word(b"bar")),
        ..Default::default()
    };

    let mut actual = input;
    expand_union(&codebase, &mut actual, &options);

    if let TAtomic::Object(TObject::Named(named)) = &actual.types[0]
        && let Some(params) = &named.type_parameters
    {
        assert!(params[0].types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"foo")
            } else {
                false
            }
        }));
        assert!(params[1].types.iter().any(|t| {
            if let TAtomic::Object(TObject::Named(named)) = t {
                named.name == ascii_lowercase_word(b"bar")
            } else {
                false
            }
        }));
    }
}
