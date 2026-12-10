#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_linter::import_tracker::ImportKind;
use mago_linter::import_tracker::ImportTracker;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file;
use mago_text_edit::TextEdit;

fn walk(tracker: &mut ImportTracker, node: Node<'_, '_>) {
    tracker.enter_node(node);
    node.visit_children(&mut |child| walk(tracker, child));
    tracker.exit_node(node);
}

fn tracker_after(source: &str) -> ImportTracker {
    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Borrowed(b"test.php".as_slice()), Cow::Owned(source.as_bytes().to_vec()));
    let program = parse_file(&arena, &file);
    let mut tracker = ImportTracker::new();
    walk(&mut tracker, Node::Program(program));

    tracker
}

fn the_end_of(source: &str, needle: &str) -> u32 {
    (source.find(needle).expect("the source holds the needle") + needle.len()) as u32
}

fn text_of(edit: TextEdit) -> String {
    String::from_utf8_lossy(&edit.new_text).into_owned()
}

fn stitch(source: &str, edits: &mut [TextEdit]) -> String {
    edits.sort_by_key(|edit| edit.range.start);
    let mut output = String::new();
    let mut cursor: u32 = 0;
    for edit in edits.iter() {
        output.push_str(&source[cursor as usize..edit.range.start as usize]);
        output.push_str(&String::from_utf8_lossy(&edit.new_text));
        cursor = edit.range.end;
    }
    output.push_str(&source[cursor as usize..]);

    output
}

const IN_APP: &str = "<?php\n\nnamespace App;\n\n$x = 1;\n";
const GLOBAL: &str = "<?php\n\n$x = 1;\n";

#[test]
fn a_name_imports_nothing_before_the_php_tag() {
    let mut tracker = ImportTracker::new();

    assert!(tracker.import(b"Foo\\Bar", ImportKind::Name).is_none());
}

#[test]
fn an_import_adds_a_use_and_names_the_short_name() {
    let mut tracker = tracker_after(IN_APP);

    let resolution = tracker.import(b"Other\\Thing", ImportKind::Name).expect("should import");

    assert_eq!(resolution.local_name.as_bytes(), b"Thing");
    let edit = resolution.use_statement_edit.expect("a use statement edit");
    assert_eq!(edit.range.start, the_end_of(IN_APP, "namespace App;"));
    assert!(text_of(edit).contains("use Other\\Thing;"));
}

#[test]
fn the_same_name_imported_twice_emits_one_edit() {
    let mut tracker = tracker_after(IN_APP);

    let first = tracker.import(b"Other\\Thing", ImportKind::Name).unwrap();
    let second = tracker.import(b"Other\\Thing", ImportKind::Name).unwrap();

    assert!(first.use_statement_edit.is_some());
    assert!(second.use_statement_edit.is_none());
    assert_eq!(first.local_name, second.local_name);
}

#[test]
fn a_name_in_the_current_namespace_needs_no_use() {
    let mut tracker = tracker_after(IN_APP);

    let resolution = tracker.import(b"App\\User", ImportKind::Name).unwrap();

    assert_eq!(resolution.local_name.as_bytes(), b"User");
    assert!(resolution.is_already_available());
}

#[test]
fn the_current_namespace_matches_without_regard_to_case() {
    let mut tracker = tracker_after("<?php\n\nnamespace APP;\n");

    let resolution = tracker.import(b"app\\User", ImportKind::Name).unwrap();

    assert!(resolution.is_already_available());
    assert_eq!(resolution.local_name.as_bytes(), b"User");
}

#[test]
fn a_leading_backslash_does_not_change_the_current_namespace_match() {
    let mut tracker = tracker_after("<?php\n\nnamespace Foo;\n");

    let resolution = tracker.import(b"\\Foo\\Bar", ImportKind::Name).unwrap();

    assert!(resolution.is_already_available());
    assert_eq!(resolution.local_name.as_bytes(), b"Bar");
}

#[test]
fn a_nested_namespace_of_the_current_one_still_needs_a_use() {
    let mut tracker = tracker_after(IN_APP);

    let resolution = tracker.import(b"App\\Sub\\Thing", ImportKind::Name).unwrap();

    assert!(resolution.use_statement_edit.is_some());
    assert_eq!(resolution.local_name.as_bytes(), b"Thing");
}

#[test]
fn the_parent_of_the_current_namespace_still_needs_a_use() {
    let mut tracker = tracker_after("<?php\n\nnamespace App\\Sub;\n");

    let resolution = tracker.import(b"App\\Thing", ImportKind::Name).unwrap();

    assert!(resolution.use_statement_edit.is_some());
    assert_eq!(resolution.local_name.as_bytes(), b"Thing");
}

#[test]
fn a_deep_namespace_matches_its_own_names_and_not_a_near_miss() {
    let mut tracker = tracker_after("<?php\n\nnamespace Foo\\Bar\\Baz;\n");

    assert!(tracker.import(b"Foo\\Bar\\Baz\\Qux", ImportKind::Name).unwrap().is_already_available());
    assert!(tracker.import(b"Foo\\Bar\\BazX\\Thing", ImportKind::Name).unwrap().use_statement_edit.is_some());
}

#[test]
fn a_single_segment_name_in_the_global_namespace_needs_no_use() {
    let mut tracker = tracker_after(GLOBAL);

    let resolution = tracker.import(b"\\Foo", ImportKind::Name).unwrap();

    assert!(resolution.is_already_available());
    assert_eq!(resolution.local_name.as_bytes(), b"Foo");
}

#[test]
fn a_single_segment_name_in_a_namespace_still_imports() {
    let mut tracker = tracker_after(IN_APP);

    let resolution = tracker.import(b"Foo", ImportKind::Name).unwrap();

    assert!(resolution.use_statement_edit.is_some());
    assert_eq!(resolution.local_name.as_bytes(), b"Foo");
}

#[test]
fn a_namespace_named_like_the_short_name_does_not_make_it_available() {
    let mut tracker = tracker_after("<?php\n\nnamespace Foo;\n");

    let resolution = tracker.import(b"Other\\Foo", ImportKind::Name).unwrap();

    assert!(resolution.use_statement_edit.is_some());
    assert_eq!(resolution.local_name.as_bytes(), b"Foo");
}

#[test]
fn a_name_without_a_short_part_imports_nothing() {
    let mut tracker = tracker_after(IN_APP);

    for fqn in [&b""[..], b"\\", b"\\\\\\\\", b"Foo\\", b"A\\B\\C\\", b"\\A\\B\\"] {
        assert!(tracker.import(fqn, ImportKind::Name).is_none(), "`{}`", String::from_utf8_lossy(fqn));
    }
}

#[test]
fn consecutive_backslashes_stay_in_the_namespace_part() {
    let mut tracker = tracker_after(IN_APP);

    let resolution = tracker.import(b"Foo\\\\Bar", ImportKind::Name).unwrap();

    assert_eq!(resolution.local_name.as_bytes(), b"Bar");
    assert!(text_of(resolution.use_statement_edit.unwrap()).contains("use Foo\\\\Bar;"));
}

#[test]
fn a_long_name_keeps_its_whole_path_in_the_use_and_a_deep_one_does_not_panic() {
    let mut tracker = tracker_after(IN_APP);

    let long = tracker.import(b"A\\B\\C\\D\\E\\F\\G\\H\\I\\J\\K\\Target", ImportKind::Name).unwrap();
    assert_eq!(long.local_name.as_bytes(), b"Target");
    assert!(text_of(long.use_statement_edit.unwrap()).contains("use A\\B\\C\\D\\E\\F\\G\\H\\I\\J\\K\\Target;"));

    let segments: Vec<String> = (0..100).map(|index| format!("N{index:03}")).collect();
    let deep = tracker.import(format!("{}\\Deepest", segments.join("\\")).as_bytes(), ImportKind::Name).unwrap();
    let text = text_of(deep.use_statement_edit.unwrap());
    assert!(text.contains("N000\\"));
    assert!(text.contains("\\N099\\Deepest;"));
}

#[test]
fn a_class_import_of_an_existing_short_name_is_refused() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse Other\\User;\n");

    assert!(tracker.import(b"App\\User", ImportKind::Name).is_none());
    assert!(tracker.import(b"Third\\User", ImportKind::Name).is_none());
}

#[test]
fn a_global_name_is_refused_when_a_use_already_takes_its_short_name() {
    let mut tracker = tracker_after("<?php\n\nuse Foo\\Bar;\n");

    assert!(tracker.import(b"Bar", ImportKind::Name).is_none());
}

#[test]
fn a_class_declared_in_the_file_blocks_a_class_import_of_its_name() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nclass User {}\n");

    assert!(tracker.import(b"Other\\User", ImportKind::Name).is_none());
}

#[test]
fn an_alias_is_the_local_name_of_the_name_it_imports() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse Foo\\Bar as Alias1;\n");

    for _ in 0..3 {
        let resolution = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap();
        assert_eq!(resolution.local_name.as_bytes(), b"Alias1");
        assert!(resolution.use_statement_edit.is_none());
    }
}

#[test]
fn an_alias_takes_its_short_name_from_a_later_import() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse X\\Y\\Z as Bar;\n");

    assert!(tracker.import(b"Other\\Bar", ImportKind::Name).is_none());
    assert!(tracker.import(b"Other\\Baz", ImportKind::Name).is_some());
}

#[test]
fn a_leading_backslash_matches_a_use_without_one() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse Foo\\Bar;\n");

    let resolution = tracker.import(b"\\Foo\\Bar", ImportKind::Name).unwrap();

    assert!(resolution.is_already_available());
    assert_eq!(resolution.local_name.as_bytes(), b"Bar");
}

#[test]
fn class_imports_match_without_regard_to_case() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse Other\\User;\n");
    assert!(tracker.import(b"App\\user", ImportKind::Name).is_none());

    let mut tracker = tracker_after(IN_APP);
    let first = tracker.import(b"foo\\bar", ImportKind::Name).unwrap();
    let second = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap();
    assert!(first.use_statement_edit.is_some());
    assert!(second.use_statement_edit.is_none());
}

#[test]
fn reserved_type_names_are_not_importable_as_classes_in_any_case() {
    let mut tracker = tracker_after(IN_APP);

    for name in [
        "int", "integer", "float", "double", "bool", "boolean", "string", "array", "object", "callable", "iterable",
        "mixed", "void", "never", "self", "static", "parent", "true", "false", "null",
    ] {
        let upper = name.to_ascii_uppercase();
        assert!(tracker.import(format!("\\{name}").as_bytes(), ImportKind::Name).is_none(), "`{name}`");
        assert!(tracker.import(format!("\\{upper}").as_bytes(), ImportKind::Name).is_none(), "`{upper}`");
    }
    assert!(tracker.import(b"\\User", ImportKind::Name).is_some());
}

#[test]
fn reserved_names_do_not_block_functions_and_only_scalar_literals_block_constants() {
    let mut tracker = tracker_after(IN_APP);

    assert!(tracker.import(b"Other\\int", ImportKind::Function).is_some());
    assert!(tracker.import(b"Other\\void", ImportKind::Function).is_some());
    assert!(tracker.import(b"Other\\strlen", ImportKind::Function).is_some());

    assert!(tracker.import(b"Other\\int", ImportKind::Constant).is_some());
    assert!(tracker.import(b"Other\\void", ImportKind::Constant).is_some());
    assert!(tracker.import(b"Other\\TRUE", ImportKind::Constant).is_none());
    assert!(tracker.import(b"Other\\False", ImportKind::Constant).is_none());
    assert!(tracker.import(b"Other\\NULL", ImportKind::Constant).is_none());
    assert!(tracker.import(b"Other\\FOO", ImportKind::Constant).is_some());
}

#[test]
fn a_class_import_does_not_block_a_function_import_of_the_same_short_name() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse Other\\foo;\n");

    let function = tracker.import(b"App\\Util\\foo", ImportKind::Function).expect("import");

    assert_eq!(function.local_name.as_bytes(), b"foo");
    assert!(function.use_statement_edit.is_some());
}

#[test]
fn a_function_import_blocks_a_function_and_not_a_class_of_the_same_short_name() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse function Other\\strlen;\n");

    assert!(tracker.import(b"Third\\strlen", ImportKind::Function).is_none());
    assert!(tracker.import(b"Third\\Strlen", ImportKind::Name).is_some());
}

#[test]
fn a_class_and_a_function_with_the_same_short_name_both_import() {
    let mut tracker = tracker_after(IN_APP);

    let class = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap();
    let function = tracker.import(b"Foo\\bar", ImportKind::Function).unwrap();

    assert!(class.use_statement_edit.is_some());
    assert!(function.use_statement_edit.is_some());
}

#[test]
fn a_declared_class_function_or_constant_blocks_only_its_own_kind() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nclass Foo {}\n");
    assert!(tracker.import(b"Other\\foo", ImportKind::Function).is_some());
    assert!(tracker.import(b"Other\\FOO", ImportKind::Constant).is_some());

    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nfunction foo() {}\n");
    assert!(tracker.import(b"Other\\Foo", ImportKind::Name).is_some());
    assert!(tracker.import(b"Other\\FOO", ImportKind::Constant).is_some());
    assert!(tracker.import(b"Other\\unrelated", ImportKind::Function).is_some());

    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nconst FOO = 1;\n");
    assert!(tracker.import(b"Other\\Foo", ImportKind::Name).is_some());
    assert!(tracker.import(b"Other\\foo", ImportKind::Function).is_some());
}

#[test]
fn constant_imports_are_case_sensitive_in_the_short_name_and_not_in_the_namespace() {
    let mut tracker = tracker_after("<?php\n\nnamespace App;\n\nuse const Other\\FOO;\n");
    let lower = tracker.import(b"Other\\foo", ImportKind::Constant).unwrap();
    assert_eq!(lower.local_name.as_bytes(), b"foo");
    assert!(lower.use_statement_edit.is_some());

    let mut tracker = tracker_after(IN_APP);
    let first = tracker.import(b"App\\Other\\FOO", ImportKind::Constant).unwrap();
    let second = tracker.import(b"app\\OTHER\\FOO", ImportKind::Constant).unwrap();
    let third = tracker.import(b"APP\\other\\FOO", ImportKind::Constant).unwrap();
    assert!(first.use_statement_edit.is_some());
    assert!(second.use_statement_edit.is_none());
    assert!(third.use_statement_edit.is_none());
    assert_eq!(first.local_name, second.local_name);
    assert_eq!(first.local_name, third.local_name);

    let mut tracker = tracker_after(IN_APP);
    let upper = tracker.import(b"Pkg\\FOO", ImportKind::Constant).unwrap();
    let lower = tracker.import(b"Pkg\\foo", ImportKind::Constant).unwrap();
    assert!(upper.use_statement_edit.is_some());
    assert!(lower.use_statement_edit.is_some());
    assert_ne!(upper.local_name, lower.local_name);
}

#[test]
fn the_same_name_in_the_three_kinds_takes_three_edits_at_one_offset() {
    let mut tracker = tracker_after(IN_APP);

    let class = tracker.import(b"Other\\foo", ImportKind::Name).unwrap();
    let function = tracker.import(b"Other\\foo", ImportKind::Function).unwrap();
    let constant = tracker.import(b"Other\\foo", ImportKind::Constant).unwrap();

    let anchor = the_end_of(IN_APP, "namespace App;");
    assert_eq!(class.use_statement_edit.unwrap().range.start, anchor);
    assert_eq!(function.use_statement_edit.unwrap().range.start, anchor);
    assert_eq!(constant.use_statement_edit.unwrap().range.start, anchor);
}

#[test]
fn a_function_import_writes_use_function_and_a_constant_import_writes_use_const() {
    let mut tracker = tracker_after(IN_APP);

    let function = tracker.import(b"Other\\strlen", ImportKind::Function).unwrap().use_statement_edit.unwrap();
    let constant = tracker.import(b"Other\\PHP_EOL", ImportKind::Constant).unwrap().use_statement_edit.unwrap();

    let function = text_of(function);
    let constant = text_of(constant);
    assert!(function.contains("use function Other\\strlen;"), "got `{function}`");
    assert!(!function.contains("use const"));
    assert!(constant.contains("use const Other\\PHP_EOL;"), "got `{constant}`");
    assert!(!constant.contains("use function"));
}

#[test]
fn a_use_statement_ends_with_a_semicolon() {
    let mut tracker = tracker_after(IN_APP);

    let text = tracker.import(b"X\\Y", ImportKind::Name).unwrap().use_statement_edit.unwrap().new_text;

    let end = text.iter().rposition(|byte| !byte.is_ascii_whitespace()).map_or(0, |index| index + 1);
    assert!(text[..end].ends_with(b";"), "got `{}`", String::from_utf8_lossy(&text));
}

#[test]
fn a_use_after_a_preamble_starts_with_a_blank_line_and_one_after_a_use_with_a_newline() {
    let mut tracker = tracker_after(GLOBAL);
    let after_preamble = tracker.import(b"Pkg\\Thing", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    assert!(after_preamble.new_text.starts_with(b"\n\n"));
    assert!(text_of(after_preamble).contains("use Pkg\\Thing;"));

    let source = "<?php\n\nnamespace App;\n\nuse Other\\Thing;\n";
    let mut tracker = tracker_after(source);
    let after_use = tracker.import(b"X\\Y", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    assert_eq!(after_use.range.start, the_end_of(source, "use Other\\Thing;"));
    assert!(after_use.new_text.starts_with(b"\nuse "));
}

#[test]
fn many_imports_all_land_at_the_same_offset_and_stitch_into_the_source() {
    let mut tracker = tracker_after(IN_APP);
    let anchor = the_end_of(IN_APP, "namespace App;");

    let mut edits = Vec::new();
    let mut expected = Vec::new();
    for index in 0..100 {
        let fqn = format!("Pkg\\Class{index:03}");
        edits.push(tracker.import(fqn.as_bytes(), ImportKind::Name).unwrap().use_statement_edit.unwrap());
        expected.push(format!("use {fqn};"));
    }

    assert!(edits.iter().all(|edit| edit.range.start == anchor));
    let output = stitch(IN_APP, &mut edits);
    for use_statement in &expected {
        assert!(output.contains(use_statement), "missing `{use_statement}`");
    }
    assert!(output.contains("$x = 1;"));
    assert!(output.starts_with("<?php"));
}

#[test]
fn an_import_after_a_declare_statement_lands_after_it() {
    let source = "<?php\n\ndeclare(strict_types=1);\n\n$x = 1;\n";
    let mut tracker = tracker_after(source);

    let edit = tracker.import(b"Pkg\\Thing", ImportKind::Name).unwrap().use_statement_edit.unwrap();

    assert_eq!(edit.range.start, the_end_of(source, "declare(strict_types=1);"));
}

#[test]
fn a_new_namespace_drops_the_imports_of_the_one_before() {
    let mut tracker = tracker_after("<?php\n\nnamespace A;\n\nuse Other\\Foo;\n\nnamespace B;\n");

    let resolution = tracker.import(b"Other\\Foo", ImportKind::Name).unwrap();

    assert!(resolution.use_statement_edit.is_some());
}

#[test]
fn an_import_keeps_unicode_in_the_source_whole() {
    let source = "<?php\n\n// héllo\n$x;";
    let mut tracker = tracker_after(source);

    let first = tracker.import(b"A\\A", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    let second = tracker.import(b"B\\B", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    assert!(source.is_char_boundary(first.range.start as usize));
    assert!(source.is_char_boundary(second.range.start as usize));

    let output = stitch(source, &mut [first, second]);
    assert!(output.contains("// héllo"));
    assert!(output.contains("use A\\A;"));
    assert!(output.contains("use B\\B;"));
}

#[test]
fn a_file_that_opens_with_html_imports_in_a_php_block_before_the_echo_tag() {
    let source = "<p>Hello world</p>\n<?= $x ?>";
    let tag = source.find("<?=").unwrap() as u32;
    let mut tracker = tracker_after(source);

    let first = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    let second = tracker.import(b"Baz\\Qux", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    assert_eq!(first.range.start, tag);
    assert_eq!(second.range.start, tag);
    assert_eq!(first.new_text, b"<?php use Foo\\Bar; ?>");

    let output = stitch(source, &mut [first, second]);
    assert!(output.contains("<p>Hello world</p>"));
    assert!(output.contains("<?php use Foo\\Bar; ?>"));
    assert!(output.contains("<?php use Baz\\Qux; ?>"));
    assert!(output.ends_with("<?= $x ?>"));
}

#[test]
fn an_echo_tag_at_the_start_of_the_file_imports_at_offset_zero() {
    let mut tracker = tracker_after("<?= $x ?>");

    let class = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap().use_statement_edit.unwrap();
    let function = tracker.import(b"Other\\strlen", ImportKind::Function).unwrap().use_statement_edit.unwrap();
    let constant = tracker.import(b"Other\\PHP_EOL", ImportKind::Constant).unwrap().use_statement_edit.unwrap();

    assert_eq!(class.range.start, 0);
    assert_eq!(class.new_text, b"<?php use Foo\\Bar; ?>");
    assert_eq!(function.new_text, b"<?php use function Other\\strlen; ?>");
    assert_eq!(constant.new_text, b"<?php use const Other\\PHP_EOL; ?>");
}

#[test]
fn a_php_tag_before_an_echo_tag_keeps_the_php_anchor() {
    let source = "<?php\n\n$a = 1;\n?>\n<p>Hi</p>\n<?= $x ?>";
    let mut tracker = tracker_after(source);

    let edit = tracker.import(b"Foo\\Bar", ImportKind::Name).unwrap().use_statement_edit.unwrap();

    assert!(edit.new_text.starts_with(b"\n\n"));
    assert!(text_of(edit).contains("use Foo\\Bar;"));
}
