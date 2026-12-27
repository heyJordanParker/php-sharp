#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::process;
use mago_formatter::Formatter;
use mago_formatter::settings::BraceStyle;
use mago_formatter::settings::FormatSettings;
use mago_php_version::PHPVersion;
use mago_span::HasSpan;
use mago_syntax::cst::Node;
use mago_syntax::cst::Program;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;

fn format_with(name: &str, code: &[u8], settings: FormatSettings) -> Result<String, String> {
    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Owned(name.as_bytes().to_vec()), Cow::Owned(code.to_vec()));
    let formatter = Formatter::new(&arena, PHPVersion::LATEST, settings);

    formatter
        .format_file(&file)
        .map(|formatted| String::from_utf8(formatted.to_vec()).expect("the formatted code is UTF-8"))
        .map_err(|error| format!("{error:?}"))
}

fn reason_of(error: &str, code: &[u8]) -> String {
    let variant = error.split(['(', ' ']).next().unwrap_or(error);
    let offset = error
        .split("start: Position { offset: ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|number| number.parse::<usize>().ok());
    let Some(offset) = offset else {
        return variant.to_owned();
    };
    let offset = offset.min(code.len());
    let from =
        code[..offset].iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1).max(offset.saturating_sub(24));
    let to =
        code[offset..].iter().position(|byte| *byte == b'\n').map_or(code.len(), |at| offset + at).min(offset + 12);

    format!(
        "{variant} at `{}` HERE `{}`",
        String::from_utf8_lossy(&code[from..offset]).trim_start(),
        String::from_utf8_lossy(&code[offset..to])
    )
}

fn format_sharp(code: &str) -> String {
    format_with("app/Shop.sharp", code.as_bytes(), FormatSettings::default()).expect("the code parses")
}

#[test]
fn a_sharp_file_is_formatted_in_the_one_style() {
    let input = "namespace App;\n\npublic class Shop\n{\n      // first\n      public int first() => 1;\n  /* second */\n  public int second() => 2;\n            // third\n            public int third() => 3;\n}\n";
    let expected = "namespace App;\n\npublic class Shop\n{\n    // first\n    public int first() => 1;\n\n    /* second */\n    public int second() => 2;\n\n    // third\n    public int third() => 3;\n}\n";

    assert_eq!(format_sharp(input), expected);
}

/// Spec section 7: a short `when` stays on the signature's line, and a long one goes on its own line under it.
#[test]
fn a_when_condition_is_formatted_after_the_parameters() {
    let input = "public class Room\n{\n    public Room(int size)   when   size > 0 {}\n    public string book(int first, int last, int adults, int children) when first >= 0 && last > first && adults >= 1 && children >= 0 => \"\";\n}\n";
    let expected = "public class Room\n{\n    public Room(int size) when size > 0 {}\n\n    public string book(int first, int last, int adults, int children)\n        when first >= 0 && last > first && adults >= 1 && children >= 0 => \"\";\n}\n";

    assert_eq!(format_sharp(input), expected);
}

/// Each node's kind and, for a node with no child, the source text it covers: the tree without its spans.
fn shape(program: &Program<'_>) -> Vec<String> {
    fn walk(node: Node<'_, '_>, source: &[u8], shape: &mut Vec<String>) {
        // A law a class owes is read from text past the source, and the formatter writes none of it.
        if node.span().start.offset as usize >= source.len() && !source.is_empty() {
            return;
        }
        if let Node::AttributeList(list) = node
            && let Some(target) = &list.target
        {
            shape.push(format!("AttributeTarget {}", String::from_utf8_lossy(target.name.value)));
        }
        let children = node.children();
        if children.is_empty() {
            let span = node.span();
            let text = String::from_utf8_lossy(&source[span.start.offset as usize..span.end.offset as usize]);
            let text: String = text.chars().filter(|character| !character.is_whitespace()).collect();
            shape.push(format!("{:?} {text}", node.kind()));
        } else {
            shape.push(format!("{:?}", node.kind()));
            for child in children {
                walk(child, source, shape);
            }
        }
    }

    let mut shape = Vec::new();
    walk(Node::Program(program), program.source_text, &mut shape);

    shape
}

fn parsed_shape(name: &str, code: &[u8]) -> Result<Vec<String>, String> {
    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Owned(name.as_bytes().to_vec()), Cow::Owned(code.to_vec()));
    let program = parse_file_with_settings(&arena, &file, ParserSettings::default());
    if let Some(error) = program.errors.first() {
        return Err(format!("{error:?}"));
    }

    Ok(shape(program))
}

#[test]
fn formatting_every_sharp_file_twice_changes_nothing_and_keeps_its_tree() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    let listing = process::output(Command::new("git").args(["ls-files", "*.sharp"]).current_dir(&root))
        .expect("git lists the tracked files");
    let listing = String::from_utf8(listing.stdout).expect("the listing is UTF-8");
    let panicked_at = std::sync::Arc::new(Mutex::new(String::new()));
    let recorded = std::sync::Arc::clone(&panicked_at);
    std::panic::set_hook(Box::new(move |info| {
        let place =
            info.location().map(|location| format!("{}:{}", location.file(), location.line())).unwrap_or_default();
        let message = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| info.payload().downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default();
        *recorded.lock().unwrap() = format!("{place} {message}");
    }));
    let mut failures: Vec<(String, String)> = Vec::new();
    let mut checked = 0;
    for name in listing.lines() {
        let Ok(code) = std::fs::read(root.join(name)) else {
            continue;
        };
        checked += 1;
        let outcome = std::panic::catch_unwind(|| -> Result<(), String> {
            let once = format_with(name, &code, FormatSettings::default())
                .map_err(|error| format!("input: {}", reason_of(&error, &code)))?;
            let twice = format_with(name, once.as_bytes(), FormatSettings::default())
                .map_err(|error| format!("output: {}", reason_of(&error, once.as_bytes())))?;
            if once != twice {
                let (first, second) = once
                    .lines()
                    .zip(twice.lines())
                    .find(|(first, second)| first != second)
                    .unwrap_or(("(lines added or removed)", ""));

                return Err(format!("a second format changes `{}` into `{}`", first.trim(), second.trim()));
            }
            let (before, after) = (parsed_shape(name, &code)?, parsed_shape(name, once.as_bytes())?);
            if before != after {
                let at = before
                    .iter()
                    .zip(after.iter())
                    .position(|(first, second)| first != second)
                    .unwrap_or(before.len().min(after.len()));
                return Err(format!(
                    "the output's tree differs from the input's at `{}` against `{}`",
                    before.get(at).map_or("(end)", String::as_str),
                    after.get(at).map_or("(end)", String::as_str)
                ));
            }

            Ok(())
        });
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(reason)) => failures.push((reason, name.to_owned())),
            Err(_) => {
                let recorded = panicked_at.lock().unwrap().clone();
                failures
                    .push((format!("panicked at {}", recorded.chars().take(130).collect::<String>()), name.to_owned()));
            }
        }
    }
    let _ = std::panic::take_hook();

    assert!(checked > 0, "no tracked `.sharp` file");
    let mut grouped: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (reason, name) in &failures {
        grouped.entry(reason).or_default().push(name);
    }
    let mut ranked: Vec<_> = grouped.iter().collect();
    ranked.sort_by_key(|(_, names)| std::cmp::Reverse(names.len()));
    let report: Vec<String> = ranked
        .iter()
        .take(30)
        .map(|(reason, names)| {
            format!(
                "{} files, e.g. {}: {reason}",
                names.len(),
                names.iter().take(1).copied().collect::<Vec<_>>().join(", ")
            )
        })
        .collect();
    assert!(failures.is_empty(), "{} of {checked} files fail:\n{}", failures.len(), report.join("\n"));
}

#[test]
fn a_sharp_file_ignores_the_project_formatter_settings() {
    let settings =
        FormatSettings { tab_width: 2, classlike_brace_style: BraceStyle::SameLine, ..FormatSettings::default() };
    let sharp = "namespace App;\n\npublic class Shop\n{\n    public int first() => 1;\n}\n";
    let php = "<?php\n\nclass Shop\n{\n    public function first(): int\n    {\n        return 1;\n    }\n}\n";

    let formatted_sharp = format_with("app/Shop.sharp", sharp.as_bytes(), settings).unwrap();
    let formatted_php = format_with("app/Shop.php", php.as_bytes(), settings).unwrap();

    assert_eq!(formatted_sharp, sharp);
    assert!(formatted_php.contains("class Shop {\n  public function first(): int"), "{formatted_php}");
}

/// A view formats to its own bytes, whether or not the lowering refuses it, since the formatter reads the PHP# class it
/// lowers to.
#[test]
fn a_view_formats_to_its_own_bytes() {
    for view in [
        "<h1>@this.title</h1>\n\n@code {\n    [Parameter] public string title { get; init; }\n}\n",
        "<h1>@this.title\n",
    ] {
        assert_eq!(format_with("HomePage.sharphtml", view.as_bytes(), FormatSettings::default()).unwrap(), view);
    }
}

/// An attribute stands on its own line, so the method under it is laid out as it is without one.
#[test]
fn a_method_with_an_attribute_is_formatted_as_one_without() {
    let generic = "    public T? variable<T>(string name) => name is string value ? this.readTheWholeSetting<T>(\"Environment.variable\", name, value) : null;\n";
    let plain = "    public string plain(string name) => name is string value ? this.readTheWholeSettingOf(\"Environment.variable\", name, value, value) : \"\";\n";
    let attribute = "    [Deprecated(\"old\")]\n";

    for method in [generic, plain] {
        let without = format_sharp(&format!("public class Shop\n{{\n{method}}}\n"));
        let with = format_sharp(&format!("public class Shop\n{{\n{attribute}{method}}}\n"));

        assert_eq!(with, without.replace("{\n    public", &format!("{{\n{attribute}    public")));
        assert_eq!(format_sharp(&with), with);
    }
}
