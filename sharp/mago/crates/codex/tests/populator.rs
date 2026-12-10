#![allow(clippy::expect_used)]

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::shared::Shared;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferences;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::WordSet;
use mago_word::empty_word;

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;
use mago_word::word;

use mago_codex::populator::*;
use mago_codex::scanner::scan_program;

/// Scans the file `path` of `file_type` holding `code` into `codebase`.
fn scan_into(codebase: &mut CodebaseMetadata, path: &'static str, file_type: FileType, code: &'static str) {
    let file = File::new(Cow::Borrowed(path.as_bytes()), file_type, None, Cow::Borrowed(code.as_bytes()));
    let configuration =
        mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
            .into_static();
    let database = Database::single(file, configuration);
    let arena = LocalArena::new();
    for file in database.files() {
        let program = parse_file(&arena, &file);
        let resolved_names = NameResolver::new(&arena).resolve(program);
        codebase.extend(scan_program(&arena, &file, program, &resolved_names, mago_php_version::PHPVersion::LATEST));
    }
}

/// The codebase of the one file `code` and the references its population records.
fn populated(code: &'static str) -> (CodebaseMetadata, SymbolReferences) {
    let mut codebase = CodebaseMetadata::new();
    scan_into(&mut codebase, "code.php", FileType::Host, code);
    let mut references = SymbolReferences::new();
    populate_codebase(&mut codebase, &mut references, WordSet::default(), HashSet::default());

    (codebase, references)
}

/// A population of files scanned on top of a populated base, as the prelude is, fills the entries it adds and leaves
/// each entry of the base as it was: the same copy, so a codebase that shares it copies nothing, and the rows made
/// from it.
#[test]
fn a_population_on_a_populated_base_fills_only_the_entries_it_adds() {
    let mut codebase = CodebaseMetadata::new();
    scan_into(
        &mut codebase,
        "base.php",
        FileType::Builtin,
        "<?php\nclass Apple {}\nclass Pear extends Apple {}\nfunction peel(Apple $apple): Pear { return new Pear(); }\n",
    );
    populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

    let class_likes: Vec<(Word, Shared<ClassLikeMetadata>)> =
        codebase.class_likes.iter().map(|(name, class_like)| (*name, Shared::clone(class_like))).collect();
    let function_likes: Vec<((Word, Word), Shared<FunctionLikeMetadata>)> =
        codebase.function_likes.iter().map(|(key, function_like)| (*key, Shared::clone(function_like))).collect();
    assert!(!class_likes.is_empty() && !function_likes.is_empty(), "the base holds entries");

    scan_into(
        &mut codebase,
        "added.php",
        FileType::Host,
        "<?php\nclass Grape {}\nfunction pick(Grape $grape): void {}\n",
    );
    populate_codebase(&mut codebase, &mut SymbolReferences::new(), WordSet::default(), HashSet::default());

    for (name, before) in &class_likes {
        let now = codebase.class_likes.get(name).expect("a population keeps the base's class-likes");
        assert!(Shared::ptr_eq(now, before), "{name} was copied by a population that adds other entries");
        assert!(codebase.class_like_rows().contains_key(name), "{name} lost its row");
    }
    for (key, before) in &function_likes {
        let now = codebase.function_likes.get(key).expect("a population keeps the base's function-likes");
        assert!(Shared::ptr_eq(now, before), "{key:?} was copied by a population that adds other entries");
    }
    let grape = codebase.get_class_like(word("Grape")).expect("Grape is scanned");
    assert!(grape.flags.is_populated(), "the class Grape that the population adds is populated");
    assert!(codebase.class_like_rows().contains_key(&word("grape")), "Grape has a row");
    let pick = codebase.function_likes.get(&(empty_word(), word("pick"))).expect("pick is scanned");
    assert!(pick.flags.is_populated(), "the function pick that the population adds is populated");
}

/// Each closure is the source of the references its signature makes, as a function is, so two closures of one file
/// never share one source, whose body references would then depend on which closure was populated first.
#[test]
fn two_closures_in_one_file_record_their_references_apart() {
    let (codebase, references) = populated(
        "<?php\nclass Apple {}\nclass Pear {}\n$first = function (Apple $apple): void {};\n$second = function (Pear $pear): void {};\n",
    );

    let source_of = |class: &str| {
        let class = codebase.symbols.class_key(word(class));
        let sources: Vec<ReferenceOrigin> = references.referrers_of(&(class, empty_word())).collect();
        let [ReferenceOrigin::Symbol((closure, member))] = sources[..] else {
            panic!("one closure references {class}, but its sources are {sources:?}");
        };
        assert!(member.is_empty());
        assert!(codebase.get_closure(&closure).is_some(), "{closure} is no closure");

        closure
    };

    assert_ne!(source_of("Apple"), source_of("Pear"));
}

/// A trait's private method that a class's `use` makes public is inherited by that class's children and theirs, as
/// PHP inherits it, whether the class takes it from the trait itself or through a trait that uses it.
#[test]
fn a_trait_method_made_public_by_an_alias_is_inherited_by_every_descendant() {
    for code in [
        "<?php\ntrait T { private function m(): void {} }\nclass A { use T { m as public; } }\nclass B extends A {}\nclass C extends B {}\n",
        "<?php\ntrait T2 { private function m(): void {} }\ntrait T1 { use T2; }\nclass A { use T1 { m as public; } }\nclass B extends A {}\nclass C extends B {}\n",
    ] {
        let (codebase, _) = populated(code);
        let c = codebase.get_class_like(word("C")).expect("C is scanned");

        assert!(c.declaring_method_ids.contains_key(&word("m")), "C inherits no `m` in:\n{code}");
    }
}
