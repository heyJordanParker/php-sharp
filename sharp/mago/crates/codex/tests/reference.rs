#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::symbol::SymbolIdentifier;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::WordSet;

use mago_codex::reference::*;
use mago_word::empty_word;
use mago_word::word;

/// The symbols the body of `source` references.
fn body_references_from(refs: &SymbolReferences, source: SymbolIdentifier) -> Vec<SymbolIdentifier> {
    let mut targets = Vec::new();
    refs.for_each_reference(|origin, target, kind| {
        if origin == ReferenceOrigin::Symbol(source) && kind == SymbolReferenceKind::Body {
            targets.push(target);
        }
    });
    targets
}

fn make_refs_with_body(entries: Vec<(SymbolIdentifier, Vec<SymbolIdentifier>)>) -> SymbolReferences {
    let mut refs = SymbolReferences::new();
    for (key, values) in entries {
        for value in values {
            refs.add_symbol_reference(key, value, false);
        }
    }
    refs
}

#[test]
fn test_for_each_reference_visits_every_reference_kind_and_origin() {
    let function = (word("consumer"), empty_word());
    let signature_function = (word("signature_consumer"), empty_word());
    let class = word("service");
    let method = (class, word("method"));
    let property = (class, word("$property"));
    let file_property = (class, word("$file_property"));
    let override_source = (word("child"), word("method"));
    let return_source = (word("return_consumer"), empty_word());
    let file = word("src/file.php");

    let mut references = SymbolReferences::new();
    assert!(references.is_empty());
    references.add_symbol_reference(function, (class, empty_word()), false);
    references.add_symbol_reference(signature_function, (class, empty_word()), true);
    references.add_property_read_reference(ReferenceOrigin::Symbol(method), property);
    references.add_property_write_reference(ReferenceOrigin::Symbol(function), property);
    references.add_overridden_member_reference(override_source, method);
    references.add_functionlike_return_reference(return_source, method);
    references.add_reference(ReferenceOrigin::File(file), method, false);
    references.add_file_reference_to_class_member(file, property, true);
    references.add_property_read_reference(ReferenceOrigin::File(file), file_property);
    references.add_property_write_reference(ReferenceOrigin::File(file), file_property);
    assert!(!references.is_empty());

    let mut visited = HashSet::default();
    references.for_each_reference(|source, target, kind| {
        visited.insert((source, target, kind));
    });

    assert!(visited.contains(&(ReferenceOrigin::Symbol(function), (class, empty_word()), SymbolReferenceKind::Body)));
    assert!(visited.contains(&(
        ReferenceOrigin::Symbol(signature_function),
        (class, empty_word()),
        SymbolReferenceKind::Signature,
    )));
    assert!(visited.contains(&(ReferenceOrigin::Symbol(method), property, SymbolReferenceKind::PropertyRead)));
    assert!(visited.contains(&(ReferenceOrigin::Symbol(function), property, SymbolReferenceKind::PropertyWrite)));
    assert!(visited.contains(&(
        ReferenceOrigin::Symbol(override_source),
        method,
        SymbolReferenceKind::OverriddenMember,
    )));
    assert!(visited.contains(&(
        ReferenceOrigin::Symbol(return_source),
        method,
        SymbolReferenceKind::FunctionLikeReturn,
    )));
    assert!(visited.contains(&(ReferenceOrigin::File(file), method, SymbolReferenceKind::Body)));
    assert!(visited.contains(&(ReferenceOrigin::File(file), property, SymbolReferenceKind::Signature)));
    assert!(visited.contains(&(ReferenceOrigin::File(file), file_property, SymbolReferenceKind::PropertyRead)));
    assert!(visited.contains(&(ReferenceOrigin::File(file), file_property, SymbolReferenceKind::PropertyWrite)));
    assert_eq!(references.count_property_reads(&file_property), 1);
    assert_eq!(references.count_property_writes(&file_property), 1);
}

#[test]
fn test_restore_references_for_safe_symbols_restores_missing_body_refs() {
    let class_a = word("class_a");
    let class_b = word("class_b");
    let method_foo = word("foo");
    let method_bar = word("bar");

    let previous = make_refs_with_body(vec![
        ((class_a, method_foo), vec![(class_b, empty_word())]),
        ((class_b, method_bar), vec![(class_a, empty_word())]),
    ]);

    let mut current = make_refs_with_body(vec![((class_b, method_bar), vec![(class_a, empty_word())])]);

    let safe_symbols = WordSet::default();
    let mut safe_members = HashSet::default();
    safe_members.insert((class_a, method_foo));

    current.restore_references_for_safe_symbols(&previous, &safe_symbols, &safe_members);

    assert!(!body_references_from(&current, (class_a, method_foo)).is_empty());
    let restored = body_references_from(&current, (class_a, method_foo));
    assert!(restored.contains(&(class_b, empty_word())));

    assert!(!body_references_from(&current, (class_b, method_bar)).is_empty());
}

#[test]
fn test_restore_references_does_not_overwrite_existing() {
    let class_a = word("class_a");
    let class_b = word("class_b");
    let class_c = word("class_c");
    let method_foo = word("foo");

    let previous = make_refs_with_body(vec![((class_a, method_foo), vec![(class_b, empty_word())])]);

    let mut current = make_refs_with_body(vec![((class_a, method_foo), vec![(class_c, empty_word())])]);

    let safe_symbols = WordSet::default();
    let mut safe_members = HashSet::default();
    safe_members.insert((class_a, method_foo));

    current.restore_references_for_safe_symbols(&previous, &safe_symbols, &safe_members);

    let refs = body_references_from(&current, (class_a, method_foo));
    assert!(refs.contains(&(class_c, empty_word())));
    assert!(!refs.contains(&(class_b, empty_word())));
}

#[test]
fn test_restore_references_for_safe_top_level_symbols() {
    let func_a = word("func_a");
    let class_b = word("class_b");

    let previous = make_refs_with_body(vec![((func_a, empty_word()), vec![(class_b, empty_word())])]);

    let mut current = SymbolReferences::new();

    let mut safe_symbols = WordSet::default();
    safe_symbols.insert(func_a);
    let safe_members = HashSet::default();

    current.restore_references_for_safe_symbols(&previous, &safe_symbols, &safe_members);

    assert!(!body_references_from(&current, (func_a, empty_word())).is_empty());
    let restored = body_references_from(&current, (func_a, empty_word()));
    assert!(restored.contains(&(class_b, empty_word())));
}

#[test]
fn test_restore_skips_non_safe_symbols() {
    let func_a = word("func_a");
    let class_b = word("class_b");
    let previous = make_refs_with_body(vec![((func_a, empty_word()), vec![(class_b, empty_word())])]);

    let mut current = SymbolReferences::new();

    let safe_symbols = WordSet::default();
    let safe_members = HashSet::default();

    current.restore_references_for_safe_symbols(&previous, &safe_symbols, &safe_members);

    assert!(body_references_from(&current, (func_a, empty_word())).is_empty());
}

#[test]
fn test_get_invalid_symbols_basic_cascade() {
    let class_a = word("class_a");
    let class_b = word("class_b");
    let method_foo = word("foo");

    let mut refs = SymbolReferences::new();
    refs.add_symbol_reference((class_b, method_foo), (class_a, empty_word()), true);

    let mut diff = mago_codex::diff::CodebaseDiff::new();
    let mut changed = HashSet::default();
    changed.insert((class_a, empty_word()));
    diff = diff.with_changed(changed);

    let (invalid, partially_invalid, invalid_files) = refs.get_invalid_symbols(&CodebaseMetadata::default(), &diff);

    assert!(invalid.contains(&(class_a, empty_word())));
    assert!(invalid.contains(&(class_b, method_foo)));
    assert!(partially_invalid.contains(&class_b));
    assert!(invalid_files.is_empty());
}

#[test]
fn test_get_invalid_symbols_tracks_file_origins() {
    let changed_class = word("changed_class");
    let file = word("src/bootstrap.php");
    let mut references = SymbolReferences::new();
    references.add_reference(ReferenceOrigin::File(file), (changed_class, empty_word()), false);

    let mut diff = mago_codex::diff::CodebaseDiff::new();
    let mut changed = HashSet::default();
    changed.insert((changed_class, empty_word()));
    diff = diff.with_changed(changed);

    let (_, _, invalid_files) = references.get_invalid_symbols(&CodebaseMetadata::default(), &diff);
    assert_eq!(invalid_files.len(), 1);
    assert!(invalid_files.contains(&file));
}

/// A method added to a class changes what the class and each class that inherits it hold. A signature that names the
/// class reads its name, kind and type parameters, so the signatures that name those signatures stay as they were.
#[test]
fn a_member_added_to_a_class_invalidates_the_class_and_its_subclasses_and_not_the_signatures_naming_them() {
    let base = word("base");
    let child = word("child");
    let grandchild = word("grandchild");
    let holder = word("holder");
    let wrapper = word("wrapper");
    let mut references = SymbolReferences::new();
    references.add_class_like_parents(word("src/child.php"), child, vec![base]);
    references.add_class_like_parents(word("src/grandchild.php"), grandchild, vec![child]);
    references.add_symbol_reference((holder, word("item")), (base, empty_word()), true);
    references.add_symbol_reference((wrapper, word("make")), (holder, empty_word()), true);
    let changed = HashSet::from_iter([(base, word("extra"))]);
    let diff = mago_codex::diff::CodebaseDiff::new().with_changed(changed);

    let (invalid, _, _) = references.get_invalid_symbols(&CodebaseMetadata::default(), &diff);

    for class in [base, child, grandchild] {
        assert!(invalid.contains(&(class, empty_word())));
    }
    assert!(invalid.contains(&(base, word("extra"))));
    assert!(invalid.contains(&(holder, word("item"))));
    assert!(!invalid.contains(&(wrapper, word("make"))));
}

/// A change to a class itself reaches each signature that names it, and each signature that names those.
#[test]
fn a_class_changed_itself_invalidates_each_signature_naming_it_through_each_signature_naming_those() {
    let base = word("base");
    let holder = word("holder");
    let wrapper = word("wrapper");
    let mut references = SymbolReferences::new();
    references.add_symbol_reference((holder, word("item")), (base, empty_word()), true);
    references.add_symbol_reference((wrapper, word("make")), (holder, empty_word()), true);
    let diff = mago_codex::diff::CodebaseDiff::new().with_changed(HashSet::from_iter([(base, empty_word())]));

    let (invalid, _, _) = references.get_invalid_symbols(&CodebaseMetadata::default(), &diff);

    assert!(invalid.contains(&(holder, word("item"))));
    assert!(invalid.contains(&(holder, empty_word())));
    assert!(invalid.contains(&(wrapper, word("make"))));
}

/// An attribute's references are `Attribute` edges, which every other reader takes as the signature and body
/// references [`SymbolReferences::add_reference`] records for the same calls.
#[test]
fn a_class_like_s_inherits_edges_stand_until_population_forgets_the_class_like() {
    use std::borrow::Cow;

    use mago_allocator::LocalArena;
    use mago_database::Database;
    use mago_database::DatabaseReader;
    use mago_database::file::File;
    use mago_names::resolver::NameResolver;
    use mago_syntax::parser::parse_file;

    let code = "<?php\nclass Base {}\ninterface Shape {}\ntrait Logs {}\nclass Child extends Base implements Shape {\n    use Logs;\n}\n";
    let file = File::ephemeral(Cow::Borrowed(b"code.php"), Cow::Borrowed(code.as_bytes()));
    let configuration =
        mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
            .into_static();
    let database = Database::single(file, configuration);
    let mut codebase = CodebaseMetadata::new();
    let arena = LocalArena::new();
    for file in database.files() {
        let program = parse_file(&arena, &file);
        let resolved_names = NameResolver::new(&arena).resolve(program);
        codebase.extend(mago_codex::scanner::scan_program(
            &arena,
            &file,
            program,
            &resolved_names,
            mago_php_version::PHPVersion::LATEST,
        ));
    }
    let mut references = SymbolReferences::new();
    mago_codex::populator::populate_codebase(&mut codebase, &mut references, WordSet::default(), HashSet::default());
    let key = |name: &str| codebase.symbols.class_key(word(name));
    let child = key("Child");
    let inherits = |references: &SymbolReferences| {
        let mut parents: Vec<Word> = references
            .cascade_edges()
            .filter_map(|edge| match edge {
                CascadeEdge::Inherits { class, parent } if class == child => Some(parent),
                _ => None,
            })
            .collect();
        parents.sort_unstable();
        parents
    };
    let mut parents = vec![key("Base"), key("Shape"), key("Logs")];
    parents.sort_unstable();

    assert_eq!(inherits(&references), parents);
    references.remove_references_from_files(&WordSet::from_iter([word("code.php")]));
    assert_eq!(inherits(&references), parents);
    references.remove_inherits_of_class_likes(&[child]);
    assert_eq!(inherits(&references), Vec::<Word>::new());
}

#[test]
fn an_attribute_s_references_are_attribute_edges_read_as_the_references_they_stand_for() {
    let class = (word("order"), empty_word());
    let method = (word("order"), word("total"));
    let attribute = (word("tag"), empty_word());
    let constructor = (word("tag"), word("__construct"));
    let record = |add: fn(&mut SymbolReferences, ReferenceOrigin, SymbolIdentifier, bool)| {
        let mut references = SymbolReferences::new();
        add(&mut references, ReferenceOrigin::Symbol(class), attribute, true);
        add(&mut references, ReferenceOrigin::Symbol(class), constructor, false);
        add(&mut references, ReferenceOrigin::Symbol(method), attribute, true);
        add(&mut references, ReferenceOrigin::Symbol(method), constructor, false);
        references
    };
    let attributes = record(SymbolReferences::add_attribute_reference);
    let code = record(SymbolReferences::add_reference);
    let codebase = CodebaseMetadata::default();

    assert!(code.cascade_edges().all(|edge| !matches!(edge, CascadeEdge::Attribute { .. })));
    assert!(attributes.cascade_edges().all(|edge| matches!(edge, CascadeEdge::Attribute { .. })));
    let visited = |references: &SymbolReferences| {
        let mut visited = HashSet::default();
        references.for_each_reference(|source, target, kind| {
            visited.insert((source, target, kind));
        });
        visited
    };
    assert_eq!(visited(&attributes), visited(&code));
    assert_eq!(attributes.get_references_to_symbol(attribute), code.get_references_to_symbol(attribute));
    for in_signature in [true, false] {
        assert_eq!(
            attributes.count_referencing_symbols(&attribute, in_signature),
            code.count_referencing_symbols(&attribute, in_signature)
        );
    }
    let diff = mago_codex::diff::CodebaseDiff::new().with_changed(HashSet::from_iter([attribute]));
    let invalid = |references: &SymbolReferences| references.get_invalid_symbols(&codebase, &diff);
    assert_eq!(invalid(&attributes), invalid(&code));
}
/// A change whose cascade reaches more than 5,000 symbols invalidates every one of them: a chain of 6,000 classes,
/// each of whose signatures references the next, is invalid from its end to its start.
#[test]
fn a_cascade_through_6000_signatures_invalidates_each_one() {
    let class = |index: usize| word(format!("class_{index}"));
    let mut references = SymbolReferences::new();
    for index in 1..6000 {
        references.add_symbol_reference_to_symbol(class(index), class(index - 1), true);
    }
    let diff = mago_codex::diff::CodebaseDiff::new().with_changed(HashSet::from_iter([(class(0), empty_word())]));

    let (invalid, _, _) = references.get_invalid_symbols(&CodebaseMetadata::default(), &diff);

    assert!((0..6000).all(|index| invalid.contains(&(class(index), empty_word()))));
}

#[cfg(feature = "serde")]
#[test]
fn a_decoded_reference_graph_is_the_graph_it_encoded() {
    let member = |class: &str, name: &str| (word(class), word(name));
    let mut references = References::<SymbolIdentifier>::default();
    references.extend_from(member("a", "run"), [member("shared", ""), member("b", "make")]);
    references.extend_from(member("a", ""), [member("shared", "")]);
    references.extend_from(member("c", "go"), [member("shared", ""), member("b", "make")]);
    let config = bincode::config::standard();

    let encoded = bincode::serde::encode_to_vec(&references, config).unwrap();
    let (decoded, _): (References<SymbolIdentifier>, _) = bincode::serde::decode_from_slice(&encoded, config).unwrap();

    assert_eq!(decoded, references);
    let sorted = |sources: Vec<&SymbolIdentifier>| {
        let mut sources: Vec<SymbolIdentifier> = sources.into_iter().copied().collect();
        sources.sort_unstable();
        sources
    };
    for target in [member("shared", ""), member("b", "make"), member("a", "run")] {
        assert_eq!(sorted(decoded.referrers(&target).collect()), sorted(references.referrers(&target).collect()));
    }
    for class in [word("a"), word("c"), word("shared")] {
        assert_eq!(
            sorted(decoded.sources_of_class(&class).collect()),
            sorted(references.sources_of_class(&class).collect())
        );
    }
}

/// A copy of a stored graph keeps what the store gave it until a source changes, and it and its original then answer
/// each for itself, whatever was removed, added again or added new.
#[test]
fn a_changed_copy_of_a_stored_graph_is_the_graph_made_with_the_changes() {
    let member = |class: &str, name: &str| (word(class), word(name));
    let edges = |changed: &[SymbolIdentifier]| {
        let mut entries = vec![
            (member("a", "one"), vec![member("x", "run"), member("y", "run")]),
            (member("b", "one"), vec![member("x", "run")]),
            (member("b", "two"), vec![member("z", "run")]),
        ];
        if !changed.is_empty() {
            entries[2].1 = changed.to_vec();
        }

        make_refs_with_body(entries)
    };
    let bytes = mago_codex::metadata::encode_part(&edges(&[])).unwrap();
    let stored: SymbolReferences = mago_codex::metadata::decode_part(bytes).unwrap();
    assert_eq!(stored, edges(&[]));

    let sources = HashSet::from_iter([member("b", "two"), (word("b"), empty_word())]);
    let rebuilt = |targets: &[SymbolIdentifier]| {
        let mut copy = stored.clone();
        copy.remove_body_references_for_symbols(&sources, &[]);
        assert_ne!(copy, stored);
        assert!(body_references_from(&copy, member("b", "two")).is_empty());
        for (source, target) in [(member("b", "one"), member("x", "run"))]
            .into_iter()
            .chain(targets.iter().map(|target| (member("b", "two"), *target)))
        {
            copy.add_symbol_reference(source, target, false);
        }

        copy
    };
    assert_eq!(rebuilt(&[member("z", "run")]), stored);

    let other = [member("w", "run"), member("x", "stop")];
    let mut changed = rebuilt(&other);
    for _ in 0..2 {
        assert_ne!(changed, stored);
        assert_eq!(changed, edges(&other));
        assert_eq!(edges(&other), changed);
        let of_b = WordSet::from_iter([word("b")]);
        let mut visited = Vec::new();
        changed.for_each_reference_from(&WordSet::default(), &of_b, |origin, target, _| visited.push((origin, target)));
        let mut expected = Vec::new();
        edges(&other).for_each_reference(|origin, target, _| {
            if matches!(origin, ReferenceOrigin::Symbol((class, _)) if class == word("b")) {
                expected.push((origin, target));
            }
        });
        visited.sort_unstable();
        expected.sort_unstable();
        assert_eq!(visited, expected);
        // What is laid among the stored lists is the same graph.
        changed.settle();
    }
    assert_eq!(stored, edges(&[]));
}
