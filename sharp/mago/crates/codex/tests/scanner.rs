#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_allocator::LocalArena;
use std::borrow::Cow;

use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_names::resolver::NameResolver;
use mago_php_version::PHPVersion;
use mago_syntax::parser::parse_file;
use mago_word::ascii_lowercase_word;
use mago_word::empty_word;
use mago_word::word;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::attribute::ConstantExpression;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::populator::populate_codebase;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_hash::HashSet;
use mago_word::WordSet;

fn scan(code: &'static str) -> CodebaseMetadata {
    let file = File::ephemeral(Cow::Borrowed(b"code.php"), Cow::Borrowed(code.as_bytes()));
    let config = DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![]).into_static();
    let database = Database::single(file, config);

    let mut codebase = CodebaseMetadata::new();
    let arena = LocalArena::new();
    for file in database.files() {
        let program = parse_file(&arena, &file);
        assert!(!program.has_errors(), "parse failed: {:?}", program.errors);
        let resolved_names = NameResolver::new(&arena).resolve(program);
        codebase.extend(scan_program(&arena, &file, program, &resolved_names, PHPVersion::LATEST));
    }
    codebase
}

fn class_flags(codebase: &CodebaseMetadata, name: &str) -> MetadataFlags {
    codebase
        .class_likes
        .get(&ascii_lowercase_word(name.as_bytes()))
        .unwrap_or_else(|| panic!("class-like `{name}` not found; have {:?}", codebase.class_likes.keys()))
        .flags
}

fn function_flags(codebase: &CodebaseMetadata, name: &str) -> MetadataFlags {
    codebase
        .function_likes
        .get(&(empty_word(), ascii_lowercase_word(name.as_bytes())))
        .unwrap_or_else(|| panic!("function `{name}` not found"))
        .flags
}

fn constant_flags(codebase: &CodebaseMetadata, name: &str) -> MetadataFlags {
    codebase.constants.get(&word(name)).unwrap_or_else(|| panic!("constant `{name}` not found")).flags
}

#[test]
fn class_in_not_class_exists_is_polyfill() {
    let code = "<?php
        if (!class_exists('Foo')) {
            class Foo {}
        }
    ";
    assert!(class_flags(&scan(code), "Foo").is_polyfill());
}

#[test]
fn interface_in_not_interface_exists_is_polyfill() {
    let code = "<?php
        if (!interface_exists('Bar')) {
            interface Bar {}
        }
    ";
    assert!(class_flags(&scan(code), "Bar").is_polyfill());
}

#[test]
fn trait_in_not_trait_exists_is_polyfill() {
    let code = "<?php
        if (!trait_exists('Mix')) {
            trait Mix {}
        }
    ";
    assert!(class_flags(&scan(code), "Mix").is_polyfill());
}

#[test]
fn enum_in_not_enum_exists_is_polyfill() {
    let code = "<?php
        if (!enum_exists('Kind')) {
            enum Kind { case A; }
        }
    ";
    assert!(class_flags(&scan(code), "Kind").is_polyfill());
}

#[test]
fn function_in_not_function_exists_is_polyfill() {
    let code = "<?php
        if (!function_exists('foo')) {
            function foo(): void {}
        }
    ";
    assert!(function_flags(&scan(code), "foo").is_polyfill());
}

#[test]
fn const_in_not_defined_is_polyfill() {
    let code = "<?php
        if (!defined('FOO')) {
            const FOO = 1;
        }
    ";
    assert!(constant_flags(&scan(code), "FOO").is_polyfill());
}

#[test]
fn define_call_in_not_defined_is_polyfill() {
    let code = "<?php
        if (!defined('BAR')) {
            define('BAR', 1);
        }
    ";
    assert!(constant_flags(&scan(code), "BAR").is_polyfill());
}

#[test]
fn class_in_else_branch_of_positive_check_is_polyfill() {
    let code = "<?php
        if (class_exists('Foo')) {
        } else {
            class Foo {}
        }
    ";
    assert!(class_flags(&scan(code), "Foo").is_polyfill());
}

#[test]
fn class_in_then_branch_of_positive_check_is_not_polyfill() {
    let code = "<?php
        if (class_exists('Foo')) {
            class Bar {}
        }
    ";
    assert!(!class_flags(&scan(code), "Bar").is_polyfill());
}

#[test]
fn top_level_class_is_not_polyfill() {
    let code = "<?php class Plain {}";
    assert!(!class_flags(&scan(code), "Plain").is_polyfill());
}

#[test]
fn class_inside_unrelated_if_is_not_polyfill() {
    let code = "<?php
        if (PHP_VERSION_ID > 80000) {
            class Modern {}
        }
    ";
    assert!(!class_flags(&scan(code), "Modern").is_polyfill());
}

#[test]
fn class_in_then_branch_when_condition_is_not_exists_check_is_not_polyfill() {
    let code = "<?php
        if (!some_other_check()) {
            class Other {}
        }
    ";
    assert!(!class_flags(&scan(code), "Other").is_polyfill());
}

#[test]
fn polyfill_flag_does_not_leak_to_siblings() {
    let code = "<?php
        if (!class_exists('Polyfilled')) {
            class Polyfilled {}
        }

        class Real {}
    ";
    let codebase = scan(code);
    assert!(class_flags(&codebase, "Polyfilled").is_polyfill());
    assert!(!class_flags(&codebase, "Real").is_polyfill());
}

#[test]
fn class_inside_else_does_not_leak_to_preceding_sibling() {
    let code = "<?php
        if (class_exists('Gate')) {
            class Sibling {}
        } else {
            class Gate {}
        }
    ";
    let codebase = scan(code);
    assert!(!class_flags(&codebase, "Sibling").is_polyfill());
    assert!(class_flags(&codebase, "Gate").is_polyfill());
}

#[test]
fn class_nested_inside_polyfill_guard_is_still_polyfill() {
    let code = "<?php
        if (!class_exists('Wrapper')) {
            if (PHP_VERSION_ID >= 80000) {
                class Wrapper {}
            }
        }
    ";
    assert!(class_flags(&scan(code), "Wrapper").is_polyfill());
}

#[test]
fn nested_polyfill_guards_unwind_correctly() {
    let code = "<?php
        if (!class_exists('A')) {
            class A {}
        }
        class B {}
        if (!class_exists('C')) {
            class C {}
        }
        class D {}
    ";
    let codebase = scan(code);
    assert!(class_flags(&codebase, "A").is_polyfill());
    assert!(!class_flags(&codebase, "B").is_polyfill());
    assert!(class_flags(&codebase, "C").is_polyfill());
    assert!(!class_flags(&codebase, "D").is_polyfill());
}

#[test]
fn polyfill_within_namespace_gets_full_fqn_flagged() {
    let code = r#"<?php
        namespace Pkg;
        if (!class_exists('Pkg\\Stub')) {
            class Stub {}
        }
    "#;
    assert!(class_flags(&scan(code), "Pkg\\Stub").is_polyfill());
}

#[test]
fn class_in_alternative_syntax_then_branch_is_polyfill() {
    let code = "<?php
        if (!class_exists('Alt')):
            class Alt {}
        endif;
    ";
    assert!(class_flags(&scan(code), "Alt").is_polyfill());
}

#[test]
fn class_in_alternative_syntax_else_branch_is_polyfill() {
    let code = "<?php
        if (class_exists('AltElse')):
        else:
            class AltElse {}
        endif;
    ";
    assert!(class_flags(&scan(code), "AltElse").is_polyfill());
}

#[test]
fn leading_backslash_on_guard_function_is_recognized() {
    let code = r#"<?php
        if (!\class_exists('Qualified')) {
            class Qualified {}
        }
    "#;
    assert!(class_flags(&scan(code), "Qualified").is_polyfill());
}

#[test]
fn guard_function_case_insensitive() {
    let code = "<?php
        if (!CLASS_EXISTS('Uppercase')) {
            class Uppercase {}
        }
    ";
    assert!(class_flags(&scan(code), "Uppercase").is_polyfill());
}

#[test]
fn parenthesized_guard_expression_is_recognized() {
    let code = "<?php
        if (!(class_exists('Parenned'))) {
            class Parenned {}
        }
    ";
    assert!(class_flags(&scan(code), "Parenned").is_polyfill());
}

#[test]
fn doubly_parenthesized_guard_is_recognized() {
    let code = "<?php
        if ((!((class_exists('DoubleParen'))))) {
            class DoubleParen {}
        }
    ";
    assert!(class_flags(&scan(code), "DoubleParen").is_polyfill());
}

#[test]
fn class_in_elseif_branch_is_not_polyfill() {
    let code = "<?php
        if (false) {
        } elseif (!class_exists('Never')) {
            class Never {}
        }
    ";
    assert!(!class_flags(&scan(code), "Never").is_polyfill());
}

#[test]
fn merge_non_polyfill_overrides_polyfill() {
    let mut stub = scan(
        "<?php
        if (!class_exists('Shared')) {
            class Shared {}
        }
    ",
    );
    let real = scan("<?php class Shared { public int $x = 1; }");
    stub.extend(real);
    let flags = class_flags(&stub, "Shared");
    assert!(!flags.is_polyfill(), "polyfill should have been replaced by real: flags = {flags:?}");
}

#[test]
fn merge_polyfill_does_not_override_non_polyfill() {
    let mut real = scan("<?php class Shared { public int $x = 1; }");
    let stub = scan(
        "<?php
        if (!class_exists('Shared')) {
            class Shared {}
        }
    ",
    );
    real.extend(stub);
    assert!(!class_flags(&real, "Shared").is_polyfill());
}

#[test]
fn merge_only_polyfill_is_kept() {
    let codebase = scan(
        "<?php
        if (!class_exists('OnlyStub')) {
            class OnlyStub {}
        }
    ",
    );
    assert!(class_flags(&codebase, "OnlyStub").is_polyfill());
}

#[test]
fn merge_function_non_polyfill_overrides_polyfill() {
    let mut stub = scan(
        "<?php
        if (!function_exists('array_is_list')) {
            function array_is_list(array $arr): bool { return true; }
        }
    ",
    );
    let real = scan("<?php function array_is_list(array $arr): bool { return false; }");
    stub.extend(real);
    assert!(!function_flags(&stub, "array_is_list").is_polyfill());
}

#[test]
fn merge_constant_non_polyfill_overrides_polyfill() {
    let mut stub = scan(
        "<?php
        if (!defined('MY_CONST')) {
            const MY_CONST = 1;
        }
    ",
    );
    let real = scan("<?php const MY_CONST = 2;");
    stub.extend(real);
    assert!(!constant_flags(&stub, "MY_CONST").is_polyfill());
}

#[test]
fn phpunit_test_case_stub_scenario_prefers_real() {
    let mut codebase = scan(
        r#"<?php
        namespace PHPUnit\Framework;

        if (!class_exists('PHPUnit\\Framework\\TestCase')) {
            abstract class TestCase {}
        }
    "#,
    );
    let real = scan(
        r#"<?php
        namespace PHPUnit\Framework {
            abstract class Assert {}
            abstract class TestCase extends Assert {}
        }
    "#,
    );
    codebase.extend(real);

    let tc = codebase
        .class_likes
        .get(&ascii_lowercase_word(b"PHPUnit\\Framework\\TestCase"))
        .expect("TestCase should be present in merged codebase");

    // The scan keeps the parent as written, and the populator keys it.
    assert!(!tc.flags.is_polyfill(), "merged TestCase should be the real definition");
    assert_eq!(tc.direct_parent_class.map(|p| p.to_string()), Some("PHPUnit\\Framework\\Assert".to_owned()));
}

#[test]
fn scans_class_like_aliases() {
    let mut codebase = scan(
        r#"<?php
        namespace App;

        class Original {}
        class Existing {}

        class_alias(Original::class, Alias::class);
        class_alias(Alias::class, 'App\Chain');
        class_alias(Original::class, Existing::class);
        class_alias('App\Missing', 'App\MissingAlias');
        class_alias('App\CycleB', 'App\CycleA');
        class_alias('App\CycleA', 'App\CycleB');
    "#,
    );

    populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

    let original = ascii_lowercase_word(b"App\\Original");
    let alias = ascii_lowercase_word(b"App\\Alias");
    let chain = ascii_lowercase_word(b"App\\Chain");
    let existing = ascii_lowercase_word(b"App\\Existing");
    let missing = ascii_lowercase_word(b"App\\MissingAlias");
    let cycle_a = ascii_lowercase_word(b"App\\CycleA");
    let cycle_b = ascii_lowercase_word(b"App\\CycleB");

    assert_eq!(codebase.class_like_aliases.get(&alias), Some(&original));
    assert_eq!(codebase.class_like_aliases.get(&chain), Some(&original));
    assert!(!codebase.class_like_aliases.contains_key(&existing));
    assert!(!codebase.class_like_aliases.contains_key(&missing));
    assert!(!codebase.class_like_aliases.contains_key(&cycle_a));
    assert!(!codebase.class_like_aliases.contains_key(&cycle_b));
    assert!(codebase.class_likes[&original].aliases.contains(&alias));
    assert!(codebase.class_likes[&original].aliases.contains(&chain));
    assert_eq!(codebase.symbols.get_kind(alias), Some(mago_codex::symbol::SymbolKind::Class));
}

fn scan_on_a_small_stack(code: String) -> CodebaseMetadata {
    std::thread::Builder::new()
        .stack_size(128 * 1024)
        .spawn(move || scan(Box::leak(code.into_boxed_str())))
        .expect("the thread starts")
        .join()
        .expect("the scan returns")
}

fn function<'codebase>(codebase: &'codebase CodebaseMetadata, name: &str) -> &'codebase FunctionLikeMetadata {
    codebase
        .function_likes
        .get(&(empty_word(), ascii_lowercase_word(name.as_bytes())))
        .unwrap_or_else(|| panic!("function `{name}` not found"))
}

#[test]
fn a_property_default_of_100_000_terms_is_inferred_on_a_small_stack() {
    let codebase = scan_on_a_small_stack(format!(
        "<?php class Report {{ public int $total = {}; }}",
        vec!["1"; 100_000].join(" + ")
    ));

    let default_type = codebase
        .get_property(word("Report"), word("$total"))
        .and_then(|property| property.default_type_metadata.as_ref())
        .expect("the default is inferred");
    assert_eq!(default_type.type_union.get_single_literal_int_value(), Some(100_000));
}

#[test]
fn an_attribute_argument_in_509_parentheses_is_evaluated_on_a_small_stack() {
    let codebase = scan_on_a_small_stack(format!(
        "<?php #[Label({}1{})] function deep(): void {{}}",
        "(".repeat(509),
        ")".repeat(509)
    ));

    assert_eq!(function(&codebase, "deep").attributes[0].arguments[0].value, Some(ConstantExpression::Int(1)));
}

#[test]
fn a_return_negated_508_times_infers_its_assertions_on_a_small_stack() {
    let codebase = scan_on_a_small_stack(format!(
        "<?php function deep(mixed $value): bool {{ return {}is_int($value); }}",
        "!".repeat(508)
    ));

    assert!(function(&codebase, "deep").if_true_assertions.contains_key(&word("$value")));
}

#[test]
fn a_global_in_509_nested_blocks_is_collected_on_a_small_stack() {
    let codebase = scan_on_a_small_stack(format!(
        "<?php function deep(): void {{ {}global $total;{} }}",
        "{".repeat(509),
        "}".repeat(509)
    ));

    assert!(function(&codebase, "deep").globals_accessed.contains(&word("$total")));
}
