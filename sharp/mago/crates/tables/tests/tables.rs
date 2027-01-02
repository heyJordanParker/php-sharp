//! Planted mistakes, each on a line that ends in the codes today's checker reports there.

#![allow(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_syntax::cst::NodeKind;
use mago_tables::Tables;
use mago_tables::check::load::Plain;
use mago_tables::check::rules;
use mago_tables::types::INT;
use strum::IntoEnumIterator;

/// The planted plain PHP: a class's file writes its full name with `.`, and `functions.*.php` files load always.
struct Planted(PathBuf);

impl Planted {
    fn read(&self, name: &str) -> Option<File> {
        let contents = fs::read(self.0.join(name)).ok()?;
        let name = format!("vendor/{}", name.replacen('.', "/", name.matches('.').count() - 1));

        Some(File::new(name.into_bytes().into(), FileType::Vendored, None, contents.into()))
    }

    fn names(&self) -> Vec<String> {
        // A folder with no plain PHP has none.
        let mut names: Vec<_> = fs::read_dir(&self.0)
            .into_iter()
            .flatten()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();

        names
    }
}

impl Plain for Planted {
    fn project_files(&self) -> Vec<File> {
        self.names().iter().filter(|name| name.starts_with("project.")).filter_map(|name| self.read(name)).collect()
    }

    fn class(&self, full: &[u8]) -> Option<File> {
        self.read(&format!("{}.php", String::from_utf8_lossy(full).replace('\\', ".")))
    }

    fn functions(&self) -> Vec<File> {
        self.names().iter().filter(|name| name.starts_with("functions.")).filter_map(|name| self.read(name)).collect()
    }

    fn holders(&self, namespace: &[u8]) -> Vec<Vec<u8>> {
        let prefix = format!("{}.", String::from_utf8_lossy(namespace).replace('\\', "."));
        let held = self.names().into_iter().find(|name| name.starts_with(&prefix));

        held.map(|_| format!("vendor/{}", prefix.trim_end_matches('.').replace('.', "/")).into_bytes())
            .into_iter()
            .collect()
    }
}

/// Checks the cases, and returns each report as `name:line code` beside what its line expects.
fn check() -> (Vec<String>, Vec<String>, bool) {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let plain = Planted(cases.join("cases/plain"));
    let mut paths: Vec<_> = fs::read_dir(cases.join("cases"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "case"))
        .collect();
    paths.sort();

    let mut tables = Tables::default();
    tables.hosts = vec![Box::from(&b"app/Hosted/PriceRule.sharp"[..])];
    let mut arena = LocalArena::new();
    let mut sources = Vec::new();
    let mut expected = Vec::new();
    for path in paths {
        // A case's name writes the folders of its path with `.`, as `app.Admin.Web.case` is `app/Admin/Web.sharp`.
        let name = format!("{}.sharp", path.file_stem().unwrap().to_str().unwrap().replace('.', "/"));
        let source = fs::read_to_string(&path).unwrap();
        for (number, line) in source.lines().enumerate() {
            if let Some((_, codes)) = line.split_once("// expect: ") {
                expected.extend(codes.split(", ").map(|code| format!("{name}:{} {code}", number + 1)));
            }
        }
        tables.read(&arena, &File::ephemeral(name.clone().into_bytes().into(), source.clone().into_bytes().into()));
        arena.reset();
        sources.push((name, source));
    }

    let outside = plain.project_files();
    for file in &outside {
        let name = String::from_utf8_lossy(&file.name);
        for (number, line) in String::from_utf8_lossy(file.contents()).lines().enumerate() {
            if let Some((_, codes)) = line.split_once("// expect: ") {
                expected.extend(codes.split(", ").map(|code| format!("{name}:{} {code}", number + 1)));
            }
        }
    }

    let report = mago_tables::check::check(&mut tables, &plain, &mut |_, _, _| {});
    let mut reported: Vec<_> = report
        .found
        .iter()
        .map(|found| {
            let (name, source) = &sources[found.file as usize];
            let (start, end) = Tables::offset(&arena, name.as_bytes(), source.as_bytes(), found.row);
            let at = if found.closing { end.saturating_sub(1) } else { start };
            let line = source.as_bytes()[..at].split(|&byte| byte == b'\n').count();
            format!("{name}:{line} {}", found.code)
        })
        .collect();

    for repeat in &report.repeats {
        let file = outside.iter().find(|file| file.name.as_ref() as &[u8] == &*repeat.path).unwrap();
        let line = file.contents()[..repeat.offset as usize].split(|&byte| byte == b'\n').count();
        reported.push(format!("{}:{line} duplicate-definition", String::from_utf8_lossy(&file.name)));
    }
    reported.sort();
    expected.sort();

    (reported, expected, report.refuses())
}

#[test]
fn every_planted_mistake_is_reported_and_nothing_else() {
    let (reported, expected, refused) = check();

    assert_eq!(reported, expected);
    assert!(refused);
}

/// Compiling asks for the answer of a node by its kind and where it stands, so each has to be the one checked there.
#[test]
fn an_answer_is_read_at_its_node() {
    let source = "namespace App;\n\npublic class Sum\n{\n    public string label(int count)\n    {\n        \
                  const next = count + 1;\n        return `${next}`;\n    }\n}\n";
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/Sum.sharp".to_vec().into(), source.as_bytes().to_vec().into()));
    arena.reset();
    let rows = Tables::rows_by_node(&arena, b"app/Sum.sharp", source.as_bytes());
    let sum = source.find("count + 1").unwrap() as u32;
    // `count + 1`, and the `count` it starts with.
    let at = |kind, length: u32| rows[&(kind, sum, sum + length)] as usize;
    let plain = Planted(PathBuf::from("none"));
    let mut read = Vec::new();

    mago_tables::check::check(&mut tables, &plain, &mut |_, answers, _| {
        read.push(answers.types[at(NodeKind::Binary, 9)]);
        read.push(answers.types[at(NodeKind::ConstantAccess, 5)]);
    });

    assert_eq!(read, [INT, INT]);
}

/// Compiling writes each type into the compiled program, in the spelling the engine parses.
#[test]
fn each_type_is_written_as_the_engine_reads_it() {
    let written = [
        "int",
        "string?",
        "List<int>",
        "Set<float>",
        "Map<string, App.Sum>",
        "Iterable<bool>",
        "App.Sum",
        "App.Sum?",
        "int|string",
        "(int|string)?",
        "[string, int]",
        "Function<int(string)>",
        "Object",
        "Any",
        "Any?",
        "App.Sum & App.Tagged",
        "(App.Sum & App.Tagged)?",
    ];
    let mut locals = String::new();
    for (number, text) in written.iter().enumerate() {
        writeln!(locals, "        {} v{number} = make();", text.replace("App.", "")).unwrap();
    }
    let source = format!(
        "namespace App;\n\npublic class Sum\n{{\n    public void all(Tagged & Sum both)\n    {{\n{locals}    }}\n}}\n\
         public interface Tagged\n{{\n}}\n"
    );
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/Sum.sharp".to_vec().into(), source.clone().into_bytes().into()));
    arena.reset();
    let rows = Tables::rows_by_node(&arena, b"app/Sum.sharp", source.as_bytes());
    let plain = Planted(PathBuf::from("none"));
    let mut read = Vec::new();

    let mut parameter = String::new();

    mago_tables::check::check(&mut tables, &plain, &mut |_, answers, classes| {
        for (number, text) in written.iter().enumerate() {
            let text = text.replace("App.", "");
            let start = source.find(&format!("{text} v{number} ")).unwrap() as u32;
            let row = rows[&(NodeKind::Hint, start, start + text.len() as u32)] as usize;
            read.push(classes.spelled(answers.types[row]));
        }
        // A parameter's, whose members are written sorted.
        let start = source.find("Tagged & Sum both").unwrap() as u32;
        let row = rows[&(NodeKind::Hint, start, start + "Tagged & Sum".len() as u32)] as usize;
        parameter = classes.spelled(answers.types[row]);
    });

    assert_eq!(read, written);
    assert_eq!(parameter, "App.Sum & App.Tagged");
}

/// Each type the runtime tests of `members`, in the class `Sum`, read, as written and as compiling writes it.
fn tested(members: &str) -> Vec<(String, String)> {
    let source = format!("namespace App;\n\npublic class Sum<TItem>\n{{\n{members}\n}}\n");
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/Sum.sharp".to_vec().into(), source.clone().into_bytes().into()));
    arena.reset();
    let rows = Tables::rows_by_node(&arena, b"app/Sum.sharp", source.as_bytes());
    let plain = Planted(PathBuf::from("none"));
    let mut read = Vec::new();

    mago_tables::check::check(&mut tables, &plain, &mut |_, answers, classes| {
        for &(row, of) in &answers.tested {
            let (&(_, start, end), _) = rows.iter().find(|&(_, &at)| at == row).unwrap();
            read.push((source[start as usize..end as usize].to_owned(), classes.spelled(of)));
        }
    });

    read
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected.iter().map(|&(written, read)| (written.to_owned(), read.to_owned())).collect()
}

#[test]
fn an_is_reads_the_type_the_engine_tests() {
    let read = tested(
        "public bool m(Any? v)\n{\n    return v is int || v is Sum<int> || v is List<int> || v is TItem\n        \
         || v is int? || v is Object || v is [];\n}",
    );

    assert_eq!(
        read,
        pairs(&[
            ("Sum<int>", "App.Sum<int>"),
            ("List<int>", "List<int>"),
            ("TItem", "$0"),
            ("int?", "int?"),
            ("Object", "Object"),
            ("[]", "List<Any?>"),
        ])
    );
}

#[test]
fn an_as_reads_the_type_the_engine_tests() {
    let read = tested("public void m(Any? v)\n{\n    const a = v as List<string>;\n    const b = v as string;\n}");

    assert_eq!(read, pairs(&[("List<string>", "List<string>")]));
}

#[test]
fn a_match_arm_reads_the_type_the_engine_tests() {
    let read = tested(
        "public int m(Any? v)\n{\n    return match (v) {\n        Set<int> s => 1,\n        string s => 2,\n        \
         _ => 3,\n    };\n}",
    );

    assert_eq!(read, pairs(&[("Set<int>", "Set<int>")]));
}

#[test]
fn a_catch_reads_the_type_parameter_it_catches() {
    let read = tested("public void m()\n{\n    try {\n        this.m();\n    } catch (TItem e) {\n    }\n}");

    assert_eq!(read, pairs(&[("TItem", "$0")]));
}

#[test]
fn a_typeof_reads_the_type_the_engine_tests() {
    let read = tested(
        "public void m()\n{\n    const a = typeof(List<int>);\n    const b = typeof(TItem);\n    \
         const c = typeof(Sum);\n    const d = typeof(List);\n}",
    );

    assert_eq!(read, pairs(&[("List<int>", "List<int>"), ("TItem", "$0")]));
}

#[test]
fn a_typeof_that_is_compared_or_passed_reads_its_type() {
    let read = tested(
        "public int m(Class<Any?> named)\n{\n    const kind = named == typeof(int) ? 1 : named == typeof(float) ? 2 : 3;\n    \
         const held = named == typeof(bool) || named == typeof(string);\n    this.take(typeof(int?));\n    \
         return kind;\n}\n\n    public void take(Class<Any?> of) {}",
    );

    assert_eq!(
        read,
        pairs(&[("int", "int"), ("float", "float"), ("bool", "bool"), ("string", "string"), ("int?", "int?")])
    );
}

#[test]
fn an_extensions_type_parameters_come_before_its_methods_own() {
    let read = tested(
        "}\n\npublic static class Members\n{\n    extension<T>(List<T> items)\n    {\n        \
         public bool held<TOther>(Any value) => value is List<T> || value is List<TOther>;\n    }",
    );

    assert_eq!(read, pairs(&[("List<T>", "List<#0>"), ("List<TOther>", "List<#1>")]));
}

#[test]
fn a_case_of_a_generic_enum_reads_the_type_arguments_of_the_value() {
    let read = tested(
        "public bool m(Choice<int> v)\n{\n    return v is Choice.Done d;\n}\n}\n\n\
         public enum Choice<T>\n{\n    case Failed;\n    case Done(T value);",
    );

    assert_eq!(read, pairs(&[("Choice.Done", "App.Choice.Done<int>")]));
}

#[test]
fn a_case_inside_a_cases_field_reads_the_type_arguments_of_that_field() {
    let read = tested(
        "public bool m(Choice<int> v)\n{\n    return v is Choice.Done(Held.Kept h);\n}\n}\n\n\
         public enum Choice<T>\n{\n    case Failed;\n    case Done(Held<List<T>> value);\n}\n\n\
         public enum Held<T>\n{\n    case Gone;\n    case Kept(T value);",
    );

    assert_eq!(read, pairs(&[("Choice.Done", "App.Choice.Done<int>"), ("Held.Kept", "App.Held.Kept<List<int>>")]));
}

#[test]
fn a_type_parameter_written_as_a_class_reads_its_type_argument() {
    let read = tested(
        "public TOther made<TOther : Made>() => new TOther();\n\n    public Made of<TOther : Made>() => TOther.make();\n\
         }\n\npublic class Made\n{\n    public static Made make() => new Made();",
    );

    assert_eq!(read, pairs(&[("TOther", "#0"), ("TOther", "#0")]));
}

/// The rules hold kinds, words and codes as numbers, which their PHP# classes name.
#[test]
fn the_numbers_the_rules_name_are_the_ones_sharp_gives() {
    let named = |class: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../rules/app/{class}.sharp"));

        fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter_map(|line| line.trim().strip_prefix("public const int ")?.strip_suffix(';')?.split_once(" = "))
            .map(|(name, number)| (name.to_owned(), number.parse::<usize>().unwrap()))
            .collect::<Vec<_>>()
    };
    // A constant's name is the kind's, the word's or the code's, in capitals with `_` between its words.
    let spelled = |text: &str| text.rsplit('\\').next().unwrap_or(text).replace(['-', '_'], "").to_ascii_uppercase();
    for (name, number) in named("Kind") {
        let kind = NodeKind::iter().nth(number).map(|kind| kind.to_string()).unwrap_or_default();
        // `Kind.CLASS` is the class's own name, so the constant for a class is `CLASS_NODE`.
        assert_eq!(spelled(&kind), spelled(name.strip_suffix("_NODE").unwrap_or(&name)), "Kind.{name}");
    }
    // A word or a code is its place in the list, from 1.
    for (class, list) in [("Word", &rules::WORDS[..]), ("Code", &rules::CODES[..])] {
        let numbers = named(class);
        assert_eq!(numbers.len(), list.len(), "{class}");
        for (name, number) in numbers {
            assert_eq!(spelled(list[number - 1]), spelled(&name), "{class}.{name}");
        }
    }
}

/// A body the rules have every row's rule for is walked by them, and no other by them.
#[test]
fn the_rules_walk_a_body_of_returns() {
    let source = "namespace App;\n\npublic class Bare\n{\n    public void empty() { }\n\n    public void stops()\n    {\n        \
                  return;\n    }\n\n    public int counted()\n    {\n        return 1;\n    }\n\n    public string named()\n    {\n        return \"a\";\n    }\n\n    public int summed()\n    {\n        return 1 + 1;\n    }\n}\n";
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/Bare.sharp".to_vec().into(), source.as_bytes().to_vec().into()));
    arena.reset();
    let plain = Planted(PathBuf::from("none"));

    let report = mago_tables::check::check(&mut tables, &plain, &mut |_, _, _| {});

    assert_eq!(report.walked, 4);
}

/// An arrow function, a closure and a `get` hook give no literal of another type than the one they write.
#[test]
fn the_rules_check_the_literal_a_lambda_or_a_get_hook_gives() {
    let source = "<?php\n\
        $a = fn(): string => 42;\n\
        $b = fn(): float => 1;\n\
        $c = function (): int { return 'no'; };\n\
        $d = function (): string { return 'yes'; };\n\
        final class Hooks {\n\
            public string $wrong { get => 42; }\n\
            public int $right { get => 42; }\n\
            public int $stored { set => 'kept'; }\n\
        }\n";
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/lambdas.php".to_vec().into(), source.as_bytes().to_vec().into()));
    arena.reset();
    let plain = Planted(PathBuf::from("none"));

    let report = mago_tables::check::check(&mut tables, &plain, &mut |_, _, _| {});

    let lines: Vec<usize> = report
        .found
        .iter()
        .filter(|found| found.code == "invalid-return-statement")
        .map(|found| {
            source[..Tables::offset(&arena, b"app/lambdas.php", source.as_bytes(), found.row).0].matches('\n').count()
                + 1
        })
        .collect();
    assert_eq!(lines, [2, 4, 7]);
}

/// A PHP class's private property that a method reads is no unused one, promoted or declared.
#[test]
fn a_php_property_a_method_reads_is_used() {
    let source = "<?php\n\
        final class Number\n\
        {\n\
            private int $declared = 0;\n\
            public function __construct(private int $promoted) {}\n\
            public function sum(): int { return $this->declared + $this->promoted; }\n\
        }\n\
        echo new Number(1)->sum();\n";
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    tables.read(&arena, &File::ephemeral(b"app/number.php".to_vec().into(), source.as_bytes().to_vec().into()));
    arena.reset();
    let plain = Planted(PathBuf::from("none"));

    let report = mago_tables::check::check(&mut tables, &plain, &mut |_, _, _| {});

    let found: Vec<&str> = report.found.iter().map(|found| found.code).collect();
    assert_eq!(found, Vec::<&str>::new());
}

/// A plain class and its members that write no modifier are reached from another namespace.
#[test]
fn what_a_plain_class_writes_no_modifier_on_is_public() {
    let files = [
        (
            "app/Lib/Source.php",
            "<?php\nnamespace Lib;\nfinal class Source { static function value(): int { return 1; } }\n",
        ),
        (
            "app/Demo/use.php",
            "<?php\nnamespace Demo;\nuse Lib\\Source;\nfinal class Reads { function read(): int { return Source::value(); } }\n",
        ),
    ];
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    for (name, source) in files {
        tables.read(&arena, &File::ephemeral(name.as_bytes().to_vec().into(), source.as_bytes().to_vec().into()));
        arena.reset();
    }
    let plain = Planted(PathBuf::from("none"));

    let report = mago_tables::check::check(&mut tables, &plain, &mut |_, _, _| {});

    // Nothing runs these two classes, which is a finding of its own.
    let found: Vec<&str> =
        report.found.iter().map(|found| found.code).filter(|code| !code.starts_with("unused-")).collect();
    assert_eq!(found, Vec::<&str>::new());
}
