#![allow(clippy::expect_used)]

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_span::Span;
use mago_syntax::parser::parse_file;
use mago_word::word;
use ordered_float::OrderedFloat;

use mago_codex::metadata::attribute::AttributeArgumentMetadata;
use mago_codex::metadata::attribute::AttributeMetadata;
use mago_codex::metadata::attribute::ConstantExpression;
use mago_codex::scanner::scan_program;

/// The attributes of `App\Holder`, scanned from `code` in the file `name`, whose extension picks PHP or PHP#.
fn holder_attributes(name: &'static str, code: &'static str) -> Vec<AttributeMetadata> {
    let file = File::ephemeral(Cow::Borrowed(name.as_bytes()), Cow::Borrowed(code.as_bytes()));
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    assert!(!program.has_errors(), "the fixture parses: {:?}", program.errors);
    let resolved_names = NameResolver::new(&arena).resolve(program);
    let codebase = scan_program(&arena, &file, program, &resolved_names, mago_php_version::PHPVersion::LATEST);

    codebase.get_class_like(word(b"App\\Holder")).expect("Holder is scanned").attributes.clone()
}

#[test]
fn attribute_arguments_evaluate_to_constant_expressions() {
    let code = r"<?php
namespace App;

use Other\Type;

#[Type(list: new Type(Item::class, nullable: true), keys: Type::String, limit: \PHP_INT_MAX)]
#[Type([-2, 1.5, 'key' => null, true], self::class, strlen('x'))]
final class Holder {}
";
    let attributes = holder_attributes("code.php", code);
    let values =
        |index: usize| attributes[index].arguments.iter().map(|argument| argument.value.clone()).collect::<Vec<_>>();

    assert_eq!(
        values(0),
        [
            Some(ConstantExpression::New(
                word("Other\\Type"),
                vec![
                    (None, ConstantExpression::ClassName(word("App\\Item"))),
                    (Some(word("nullable")), ConstantExpression::Bool(true)),
                ],
            )),
            Some(ConstantExpression::ClassConstant(word("Other\\Type"), word("String"))),
            Some(ConstantExpression::Constant(word("PHP_INT_MAX"))),
        ]
    );

    let unsupported = values(1).pop().flatten();
    assert!(matches!(unsupported, Some(ConstantExpression::Unsupported(_))), "a call is not evaluated");
    assert_eq!(
        values(1)[..2],
        [
            Some(ConstantExpression::Array(vec![
                (None, ConstantExpression::Int(-2)),
                (None, ConstantExpression::Float(OrderedFloat(1.5))),
                (Some(ConstantExpression::String(word("key"))), ConstantExpression::Null),
                (None, ConstantExpression::Bool(true)),
            ])),
            Some(ConstantExpression::ClassName(word("App\\Holder"))),
        ]
    );
}

/// `typeof(Order)` in a PHP# attribute is PHP's `Order::class`, so it gets the value and the type its PHP twin gets.
/// `Type.String` and `Plan.Starter` get the type `Type::String` and `Plan::Starter` get, and stay member reads with
/// their spans: only the whole codebase tells a class constant from an enum's case object or a namespace's constant.
#[test]
fn a_sharp_attribute_argument_evaluates_as_its_php_twin() {
    let php = r"<?php
namespace App;

use Lib\Order;
use Lib\Plan;
use Lib\Type;

#[Type(Type::String, plan: Plan::Starter, of: Order::class, keys: [1, 2], map: ['a' => 1], item: new Type(Order::class))]
final class Holder {}
";
    let sharp = r#"namespace App;

import Lib.Order;
import Lib.Plan;
import Lib.Type;

[Type(Type.String, plan: Plan.Starter, of: typeof(Order), keys: [1, 2], map: ["a": 1], item: new Type(typeof(Order)))]
class Holder {}
"#;
    let arguments = |name, code| holder_attributes(name, code).swap_remove(0).arguments;
    let (php_arguments, sharp_arguments) = (arguments("code.php", php), arguments("code.sharp", sharp));
    let values = |arguments: &[AttributeArgumentMetadata]| {
        arguments.iter().map(|argument| argument.value.clone().expect("each argument has a value")).collect::<Vec<_>>()
    };
    let names_and_types = |arguments: &[AttributeArgumentMetadata]| {
        arguments.iter().map(|argument| (argument.name, argument.value_type.clone())).collect::<Vec<_>>()
    };
    let order = ConstantExpression::ClassName(word("Lib\\Order"));
    let shared = [
        order.clone(),
        ConstantExpression::Array(vec![(None, ConstantExpression::Int(1)), (None, ConstantExpression::Int(2))]),
        ConstantExpression::Array(vec![(Some(ConstantExpression::String(word("a"))), ConstantExpression::Int(1))]),
        ConstantExpression::New(word("Lib\\Type"), vec![(None, order)]),
    ];

    assert_eq!(names_and_types(&sharp_arguments), names_and_types(&php_arguments));
    assert_eq!(
        values(&php_arguments)[..2],
        [
            ConstantExpression::ClassConstant(word("Lib\\Type"), word("String")),
            ConstantExpression::ClassConstant(word("Lib\\Plan"), word("Starter")),
        ]
    );
    assert_eq!(values(&php_arguments)[2..], shared);
    let sharp_values = values(&sharp_arguments);
    let [
        ConstantExpression::MemberRead(type_class, string, type_span),
        ConstantExpression::MemberRead(plan_class, starter, plan_span),
        rest @ ..,
    ] = &*sharp_values
    else {
        panic!("`Type.String` and `Plan.Starter` stay member reads: {sharp_values:?}");
    };
    let written = |span: &Span| &sharp[span.start.offset as usize..span.end.offset as usize];
    assert_eq!((type_class, string, written(type_span)), (&word("Lib\\Type"), &word("String"), "Type.String"));
    assert_eq!((plan_class, starter, written(plan_span)), (&word("Lib\\Plan"), &word("Starter"), "Plan.Starter"));
    assert_eq!(rest, shared);
}
