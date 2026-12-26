#![allow(clippy::unwrap_used, clippy::expect_used, clippy::similar_names)]

use mago_allocator::LocalArena;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::reach::walk_tests;
use mago_analyzer::settings::Settings;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::populator::populate_codebase;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::membership::CanonicalFolders;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_objects::Objects;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_orchestrator::service::incremental_analysis::Part;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_word::WordSet;
use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;

use std::path::Path;
use std::sync::LazyLock;

use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_word::word;

static PLUGIN_REGISTRY: LazyLock<Arc<PluginRegistry>> =
    LazyLock::new(|| Arc::new(PluginRegistry::with_library_providers()));

fn make_database(files: Vec<(&str, &str)>) -> Database<'static> {
    let config = DatabaseConfiguration {
        workspace: Cow::Owned(Path::new("/test").to_path_buf()),
        paths: vec![Cow::Borrowed(b"src")],
        includes: vec![],
        patches: vec![],
        excludes: vec![],
        extensions: vec![Cow::Borrowed(b"php")],
        glob: mago_database::GlobSettings::default(),
    };

    let mut db = Database::new(config);
    for (name, contents) in files {
        db.add(File::new(
            Cow::Owned(name.as_bytes().to_vec()),
            FileType::Host,
            None,
            Cow::Owned(contents.as_bytes().to_vec()),
        ));
    }

    db
}

fn make_service(db: &Database<'_>) -> IncrementalAnalysisService {
    IncrementalAnalysisService::new(
        db.read_only(),
        Default::default,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work()
}

static PRELUDE_DECODES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn counted_prelude() -> (CodebaseMetadata, SymbolReferences) {
    PRELUDE_DECODES.fetch_add(1, Relaxed);
    let file = File::new(
        Cow::Borrowed(b"prelude.php"),
        FileType::Builtin,
        None,
        Cow::Borrowed(b"<?php\nfunction from_prelude(): int { return 1; }\n"),
    );
    let arena = LocalArena::new();
    let program = parse_file_with_settings(&arena, &file, ParserSettings::default());
    let resolved_names = NameResolver::new(&arena).resolve(program);
    let mut codebase = scan_program(&arena, &file, program, &resolved_names, Settings::default().version);
    let mut symbol_references = SymbolReferences::new();
    populate_codebase(&mut codebase, &mut symbol_references, WordSet::default(), HashSet::default());

    (codebase, symbol_references)
}

#[test]
fn the_prelude_is_decoded_for_each_analysis_from_scratch_and_never_kept() {
    let db = make_database(vec![("src/main.php", "<?php\nfunction main(): int { return from_prelude(); }\n")]);
    let mut service = IncrementalAnalysisService::new(
        db.read_only(),
        counted_prelude,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work();
    assert_eq!(PRELUDE_DECODES.load(Relaxed), 0);

    let first = service.analyze().expect("Full analysis failed.");
    assert!(first.issues.is_empty(), "{:#?}", first.issues);
    assert_eq!(PRELUDE_DECODES.load(Relaxed), 1);

    service.reset();
    let again = service.analyze().expect("Full analysis after a reset failed.");
    assert!(again.issues.is_empty(), "{:#?}", again.issues);
    assert_eq!(PRELUDE_DECODES.load(Relaxed), 2);
}

fn diff_issues(a: &IssueCollection, b: &IssueCollection) -> (Vec<String>, Vec<String>) {
    let sig = |i: &Issue| -> String {
        let span_info = i
            .annotations
            .iter()
            .find(|ann| ann.kind == mago_reporting::AnnotationKind::Primary)
            .map(|ann| format!("{:?}:{:?}", ann.span.file_id, ann.span.start))
            .unwrap_or_default();
        format!("{}:{}:{}", i.code.as_deref().unwrap_or("?"), span_info, i.message)
    };

    let sigs_a: HashSet<String> = a.iter().map(sig).collect();
    let sigs_b: HashSet<String> = b.iter().map(sig).collect();

    let only_a: Vec<_> = sigs_a.difference(&sigs_b).cloned().collect();
    let only_b: Vec<_> = sigs_b.difference(&sigs_a).cloned().collect();

    (only_a, only_b)
}

/// The interop matrix's reference cells, spec section 24: plain PHP calls the twin `Total` of a PHP# class, and the
/// method a plain class takes from a PHP# interface's `Defaults` trait, by its name and by an alias. The references
/// the analysis records, which the SDK's `getReferencesTo()` and `getReferencesFrom()` read, name each method the
/// call reaches by its exact name, and never its twin.
#[test]
fn the_references_of_a_plain_call_name_the_php_sharp_method_it_reaches_exactly() {
    let db = make_database(vec![
        (
            "src/Interop/Ledger.sharp",
            "namespace Interop;\n\npublic class Ledger\n{\n    public virtual int total() => 3;\n\n    public virtual int Total() => 4;\n}\n",
        ),
        (
            "src/Interop/Recording.sharp",
            "namespace Interop;\n\npublic interface Recording\n{\n    int recordEntry() => 2;\n}\n",
        ),
        (
            "src/Demo/Matrix.php",
            "<?php\n\nnamespace Demo;\n\nclass Inherits extends \\Interop\\Ledger {}\n\nclass TakesDefaults implements \\Interop\\Recording { use \\Interop\\Recording\\Defaults; }\n\nclass Aliases implements \\Interop\\Recording { use \\Interop\\Recording\\Defaults { recordEntry as entry; } }\n\nfunction upper(Inherits $o): int { return $o->Total(); }\n\nfunction taken(TakesDefaults $o): int { return $o->recordEntry(); }\n\nfunction aliased(Aliases $o): int { return $o->entry(); }\n",
        ),
    ]);
    let mut service = make_service(&db);
    service.analyze().expect("the matrix analyzes");
    let referencing = |class: &[u8], method: &[u8]| {
        service.symbol_references().count_referencing_symbols(&(word(class), word(method)), false)
    };

    assert_eq!(
        [
            referencing(b"Interop\\Ledger", b"Total"),
            referencing(b"Interop\\Ledger", b"total"),
            referencing(b"Interop\\Recording\\Defaults", b"recordEntry"),
            referencing(b"Interop\\Recording\\Defaults", b"recordentry"),
        ],
        [1, 0, 2, 0]
    );
}

#[test]
fn test_initial_analysis_runs_successfully() {
    let db = make_database(vec![(
        "src/main.php",
        "<?php\nfunction greet(string $name): string { return 'Hello ' . $name; }\n",
    )]);

    let mut service = make_service(&db);
    service.analyze().expect(
        "Initial analysis failed when it should have succeeded. Check that the parser and analyzer can handle basic PHP code."
    );
    assert!(service.is_initialized());
}

#[test]
fn issues_come_out_in_file_order() {
    let files = (0..24)
        .map(|index| {
            (format!("src/file{index}.php"), format!("<?php\nfunction f{index}(): int {{ return 'text'; }}\n"))
        })
        .collect::<Vec<_>>();
    let db = make_database(files.iter().map(|(name, contents)| (name.as_str(), contents.as_str())).collect());

    let issues = make_service(&db).analyze().expect("Full analysis failed.").issues;
    let reported = issues
        .iter()
        .filter_map(|issue| issue.annotations.iter().find(|annotation| annotation.kind.is_primary()))
        .map(|annotation| annotation.span.file_id)
        .collect::<Vec<_>>();

    let mut ordered = reported.clone();
    ordered.sort();
    assert_eq!(reported.len(), files.len(), "{issues:#?}");
    assert_eq!(reported, ordered);
}

#[test]
fn a_name_declared_in_two_files_survives_signature_edits_to_either_file() {
    let declarations = |value: &str, kind: &str| {
        format!(
            "<?php\nclass Shared {{ public function value(): {kind} {{ return {value}; }} }}\nclass_alias(Shared::class, 'Alias');\nfunction shared(): {kind} {{ return {value}; }}\nconst SHARED = {value};\n"
        )
    };
    let user = "<?php\nfunction user(): int { return (new Shared())->value() + (new Alias())->value() + shared() + SHARED; }\n";
    let first = declarations("1", "int");
    let second = declarations("2", "int");
    let mut db = make_database(vec![
        ("src/first.php", first.as_str()),
        ("src/second.php", second.as_str()),
        ("src/user.php", user),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    for (name, contents) in [
        ("src/second.php", declarations("'2'", "string")),
        ("src/second.php", second),
        ("src/first.php", declarations("'1'", "string")),
        ("src/first.php", first),
    ] {
        db.update(FileId::new(name.as_bytes()), Cow::Owned(contents.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_matches_full(&service, &db, name);
    }
}

/// A call that names a member its class lacks reads that class's members, so adding the member clears its error, and
/// removing it brings the error back, as a clean compile of each edited project does.
#[test]
fn a_member_added_after_a_call_named_it_clears_each_error_as_a_clean_compile_does() {
    let without = "<?php\nclass Base { public function run(): string { return 'ok'; } }\n";
    let with = "<?php\nclass Base {\n    const MAX = 3;\n    public int $label = 1;\n    public function run(): string { return 'ok'; }\n    public function extra(): void {}\n}\n";
    let mut db = make_database(vec![
        ("src/Base.php", without),
        ("src/take.php", "<?php\nfunction take(Base $base): void { $base->extra(); }\n"),
        ("src/read.php", "<?php\nfunction read(Base $base): mixed { return $base->label; }\n"),
        (
            "src/Holder.php",
            "<?php\nclass Holder { public Base $item; public function __construct(Base $item) { $this->item = $item; } }\n",
        ),
        (
            "src/Wrapper.php",
            "<?php\nclass Wrapper { public function make(Holder $holder): Holder { $holder->item->extra(); return $holder; } public function name(Holder $holder): mixed { return $holder->item->label; } }\n",
        ),
        ("src/limit.php", "<?php\nfunction limit(): mixed { return Base::MAX; }\n"),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    for (name, contents) in [("added", with), ("removed", without)] {
        db.update(FileId::new(b"src/Base.php"), Cow::Owned(contents.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
        assert_matches_full(&service, &db, name);
    }
}

#[test]
fn test_incremental_no_change_returns_same_result() {
    let db = make_database(vec![
        ("src/a.php", "<?php\nfunction foo(): int { return 42; }\n"),
        ("src/b.php", "<?php\nfunction bar(): string { return 'hello'; }\n"),
    ]);

    let mut service = make_service(&db);
    let initial = service.analyze().expect("Full analysis failed.");

    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    assert_eq!(initial.issues.len(), incremental.issues.len());
}

#[test]
fn test_incremental_after_body_change_matches_full() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n"),
        ("src/b.php", "<?php\nfunction use_value(): int { return get_value(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction get_value(): int { return 99; }\n".to_vec()));

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Incremental and full analysis produced different issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

/// A service restored from the state another persisted after its analysis takes up where that one left off: after
/// a body edit it analyzes the edited file alone, after a signature edit the file that reads the edited declaration
/// too, and each time it reports what a full analysis of the edited tree reports.
#[test]
fn a_restored_service_rechecks_only_what_changed_and_matches_a_full_analysis() {
    let files = vec![
        ("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n"),
        ("src/b.php", "<?php\nfunction use_value(): int { return get_value(); }\n"),
        ("src/c.php", "<?php\nfunction other(): string { return 'c'; }\n"),
    ];
    for (edit, analyzed) in [
        ("<?php\nfunction get_value(): int { return 99; }\n", vec!["src/a.php"]),
        ("<?php\nfunction get_value(): string { return 'x'; }\n", vec!["src/a.php", "src/b.php"]),
    ] {
        let mut db = make_database(files.clone());
        let mut first = make_service(&db);
        first.analyze().expect("the first analysis runs");
        let store = tempfile::tempdir().unwrap();
        let objects = Objects::at(store.path());
        let root = first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(edit.as_bytes().to_vec()));
        let mut restored = make_service(&db);
        assert!(
            restored.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the state restores"),
            "{edit}"
        );
        let incremental = restored.analyze_incremental(None).expect("the recheck runs");
        let full = make_service(&db).analyze().expect("the full analysis runs");

        let expected: HashSet<FileId> = analyzed.iter().map(|name| FileId::new(name.as_bytes())).collect();
        assert_eq!(restored.work().analyzed_files, expected, "{edit}");
        let (only_incremental, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(only_incremental.is_empty() && only_full.is_empty(), "{edit}: {only_incremental:?} {only_full:?}");
    }
}

/// State stored under another key, or with an object cut short, restores nothing, and the service stays as it was,
/// to analyze from scratch.
#[test]
fn state_under_another_key_or_cut_short_restores_nothing() {
    let db = make_database(vec![("src/a.php", "<?php\nfunction get_value(): int { return 42; }\n")]);
    let mut first = make_service(&db);
    first.analyze().expect("the first analysis runs");
    let store = tempfile::tempdir().unwrap();
    let objects = Objects::at(store.path());
    let root = first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");

    let mut restored = make_service(&db);

    assert!(
        !restored.restore(&objects, root, b"another", None, &CanonicalFolders::default()).expect("the restore runs")
    );
    let path = std::fs::read_dir(store.path().join("pack"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "pack"))
        .expect("the store holds one pack");
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(!restored.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the restore runs"));
    assert!(!restored.is_initialized());
}

/// A service restored from the store after each edit, as each `mago compile` is, encodes again only the parts the
/// edit changed: a method body edit's file, a signature edit's file and its caller's, a parent's edit and its
/// child's, an added file's, and none for a deleted file. A package's PHP# file, which every run summarizes again,
/// is never encoded again. The codebase restored from that store is the codebase restored from a store the service
/// writes whole.
#[test]
fn a_stored_service_encodes_again_only_the_parts_an_edit_changed_and_restores_what_a_whole_store_gives() {
    let mut db = make_database(vec![
        ("src/parent.php", "<?php\nclass ParentThing { public function name(): string { return 'p'; } }\n"),
        ("src/child.php", "<?php\nclass ChildThing extends ParentThing {}\n"),
        ("src/a.php", "<?php\nclass Value { public function get(): int { return 42; } }\n"),
        ("src/b.php", "<?php\nclass User { public function read(Value $value): int { return $value->get(); } }\n"),
    ]);
    let package = "vendor/acme/tools/Tools/Writer.sharp";
    db.add(File::new(
        Cow::Borrowed(package.as_bytes()),
        FileType::Vendored,
        None,
        Cow::Borrowed(&b"namespace Tools;\n\npublic class Writer\n{\n    public int write() => 1;\n}\n"[..]),
    ));
    let mut first = make_service(&db);
    first.analyze().expect("the first analysis runs");
    let store = tempfile::tempdir().unwrap();
    let objects = Objects::at(store.path());
    let mut root = first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
    let parent = "<?php\nclass ParentThing { public function name(): string { return 'p'; } public function size(): int { return 1; } }\n";
    let edits: [(&str, Option<&str>, &[&str]); 5] = [
        ("src/a.php", Some("<?php\nclass Value { public function get(): int { return 43; } }\n"), &["src/a.php"]),
        (
            "src/a.php",
            Some("<?php\nclass Value { public function get(): string { return 'x'; } }\n"),
            &["src/a.php", "src/b.php"],
        ),
        ("src/parent.php", Some(parent), &["src/parent.php", "src/child.php"]),
        ("src/new.php", Some("<?php\nclass Added { public function one(): int { return 1; } }\n"), &["src/new.php"]),
        ("src/new.php", None, &[]),
    ];
    let mut encodings = Vec::new();
    for (name, edit, encoded) in edits {
        let file_id = FileId::new(name.as_bytes());
        match edit {
            Some(code) if db.get(&file_id).is_ok() => {
                db.update(file_id, Cow::Owned(code.as_bytes().to_vec()));
            }
            Some(code) => {
                db.add(File::new(
                    Cow::Owned(name.as_bytes().to_vec()),
                    FileType::Host,
                    None,
                    Cow::Owned(code.as_bytes().to_vec()),
                ));
            }
            None => {
                db.delete(file_id);
            }
        }
        let mut service = make_service(&db);
        assert!(
            service.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the state restores"),
            "{name}"
        );
        service.analyze_incremental(None).expect("the recheck runs");

        root = service.persist(b"key", 0, &objects).expect("the state is stored").unwrap();

        let files = ["src/parent.php", "src/child.php", "src/a.php", "src/b.php", "src/new.php", package];
        let mut parts: Vec<&str> = files
            .into_iter()
            .filter(|file| service.work().encoded_parts.contains(&Part::File(FileId::new(file.as_bytes()))))
            .collect();
        if service.work().encoded_parts.contains(&Part::Shared) {
            parts.push("the shared part");
        }
        encodings.push((name, parts, encoded));
        let mut restored = make_service(&db);
        assert!(
            restored.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the state restores"),
            "{name}"
        );
        let clean = make_service(&db).analyze().expect("the clean analysis runs").issues;
        let (only_stored, only_clean) =
            diff_issues(&restored.last_issues().expect("the restored service holds an analysis"), &clean);
        assert_eq!(
            (only_stored, only_clean),
            (Vec::<String>::new(), Vec::<String>::new()),
            "{name}: the restored issues differ from a clean pass's"
        );
    }
    let (observed, expected): (Vec<_>, Vec<_>) =
        encodings.into_iter().map(|(name, parts, encoded)| ((name, parts), (name, encoded.to_vec()))).unzip();
    assert_eq!(observed, expected);
}

/// An analysis that changed nothing stores the tree it was restored from: each part encodes to the bytes it was read
/// from, so the store writes no blob again.
#[test]
fn a_restored_service_stores_the_tree_it_was_restored_from() {
    use std::fmt::Write;

    let mut methods = String::new();
    let mut values = String::new();
    for n in 0..24u32 {
        let next = (n + 1) % 24;
        writeln!(
            methods,
            "public function m{n}(Value $value): int {{ return $value->v{n}() + $this->m{next}($value); }}"
        )
        .unwrap();
        writeln!(values, "public function v{n}(): int {{ return {n}; }}").unwrap();
    }
    let db = make_database(vec![
        ("src/a.php", format!("<?php\nclass Value {{\n{values}}}\n").leak()),
        ("src/b.php", format!("<?php\nclass User {{\n{methods}}}\n").leak()),
        ("src/c.php", "<?php\nfunction total(User $user, Value $value): int { return $user->m0($value); }\n"),
    ]);
    let mut service = make_service(&db);
    service.analyze().expect("the analysis runs");
    let store = tempfile::tempdir().unwrap();
    let objects = Objects::at(store.path());
    let root = service.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");

    let mut restored = make_service(&db);
    assert!(restored.restore(&objects, root, b"key", None, &CanonicalFolders::default()).expect("the state restores"));
    let again =
        restored.persist(b"key", 0, &objects).expect("the state is stored again").expect("the service holds state");

    assert_eq!(again, root);
}

#[test]
fn test_incremental_after_signature_change_matches_full() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction compute(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction caller(): int { return compute(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(
        FileId::new(b"src/a.php"),
        Cow::Owned(b"<?php\nfunction compute(): string { return 'hello'; }\n".to_vec()),
    );

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After signature change, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_after_file_deletion_matches_full() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction helper(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction main_func(): int { return helper(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.delete(FileId::new(b"src/a.php"));

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After file deletion, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn a_php_sharp_override_of_a_plain_variadic_method_scanned_again_after_a_deletion_compiles_as_from_scratch() {
    let mut db = make_database(vec![
        (
            "src/Base.php",
            "<?php\n\nnamespace Plain;\n\nclass Base\n{\n    public function append(...$values): static\n    {\n        return $this;\n    }\n}\n",
        ),
        ("src/Other.php", "<?php\n\nnamespace Plain;\n\nclass Other {}\n"),
        (
            "src/Words.sharp",
            "namespace App;\n\nimport Plain.Base;\n\npublic class Words : Base\n{\n    public override Self append(List<Any?> values) => this;\n}\n",
        ),
    ]);
    let mut service = make_service(&db);
    service.analyze().expect("the project analyzes");

    db.delete(FileId::new(b"src/Other.php"));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("the project analyzes over its saved analysis");
    let full = make_service(&db).analyze().expect("the project analyzes from scratch");

    let refused: Vec<_> = incremental
        .issues
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("incompatible-parameter-count"))
        .map(|issue| issue.message.clone())
        .collect();
    assert_eq!(refused, Vec::<String>::new());
    assert_eq!(diff_issues(&incremental.issues, &full.issues), (vec![], vec![]));
}

#[test]
fn test_incremental_after_file_addition_matches_full() {
    let mut db = make_database(vec![("src/a.php", "<?php\nfunction existing(): int { return 1; }\n")]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.add(File::new(
        Cow::Owned(b"src/b.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(b"<?php\nfunction new_func(): int { return existing(); }\n".to_vec()),
    ));

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis after file addition failed");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis after file addition failed");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After file addition, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_revert_matches_full() {
    let original_content = "<?php\nfunction get_value(): int { return 42; }\n";
    let modified_content = "<?php\nfunction get_value(): string { return 'hello'; }\n";

    let mut db = make_database(vec![
        ("src/a.php", original_content),
        ("src/b.php", "<?php\nfunction use_it(): int { return get_value(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(modified_content.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("incremental analysis after modification failed");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(original_content.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let reverted = service.analyze_incremental(None).expect("incremental analysis after revert failed");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("full analysis after revert failed");

    let (only_incr, only_full) = diff_issues(&reverted.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After revert, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_multiple_cycles_consistent() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction compute(int $x): int { return $x * 2; }\n"),
        ("src/b.php", "<?php\nfunction wrapper(): int { return compute(5); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(
        FileId::new(b"src/a.php"),
        Cow::Owned(b"<?php\nfunction compute(int $x): int { return $x * 3; }\n".to_vec()),
    );
    service.update_database(db.read_only());
    let cycle1 = service.analyze_incremental(None).expect("First incremental analysis failed");
    let cycle2 = service.analyze_incremental(None).expect("Second incremental analysis failed");

    db.update(
        FileId::new(b"src/a.php"),
        Cow::Owned(b"<?php\nfunction compute(int $x): string { return (string)($x * 3); }\n".to_vec()),
    );
    service.update_database(db.read_only());
    let cycle3 = service.analyze_incremental(None).expect("Third incremental analysis failed");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis after multiple cycles failed");

    let (only_incr, only_full) = diff_issues(&cycle3.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After multiple cycles, incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    assert_eq!(cycle1.issues.len(), cycle2.issues.len(), "No-change cycle should produce same issue count");
}

#[test]
fn test_incremental_class_inheritance_change() {
    let parent_v1 =
        concat!("<?php\n", "class Animal {\n", "    public function speak(): string { return 'generic'; }\n", "}\n",);
    let child = concat!(
        "<?php\n",
        "class Dog extends Animal {\n",
        "    public function bark(): string { return $this->speak(); }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Animal.php", parent_v1), ("src/Dog.php", child)]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let parent_v2 = concat!("<?php\n", "class Animal {\n", "    public function speak(): int { return 42; }\n", "}\n",);
    db.update(FileId::new(b"src/Animal.php"), Cow::Owned(parent_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis after class change failed");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis after class change failed");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Class inheritance change: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_type_error_introduced_and_fixed() {
    let a_valid = "<?php\nfunction get_count(): int { return 42; }\n";
    let b_code = "<?php\nfunction print_count(): void { echo get_count() + 1; }\n";

    let mut db = make_database(vec![("src/a.php", a_valid), ("src/b.php", b_code)]);

    let mut service = make_service(&db);
    let initial = service.analyze().expect("Initial analysis failed.");
    let initial_count = initial.issues.len();

    let a_broken = "<?php\nfunction get_count(): string { return 'not a number'; }\n";
    db.update(FileId::new(b"src/a.php"), Cow::Owned(a_broken.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let broken = service.analyze_incremental(None).expect("Incremental analysis after breaking change failed");

    let mut fresh_service = make_service(&db);
    let full_broken = fresh_service.analyze().expect("Full analysis after breaking change failed");
    let (only_incr, only_full) = diff_issues(&broken.issues, &full_broken.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Broken state: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    db.update(FileId::new(b"src/a.php"), Cow::Owned(a_valid.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let fixed = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service2 = make_service(&db);
    let full_fixed = fresh_service2.analyze().expect("Full analysis failed.");
    let (only_incr, only_full) = diff_issues(&fixed.issues, &full_fixed.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Fixed state: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    assert_eq!(initial_count, fixed.issues.len(), "After fix, issue count should match initial");
}

#[test]
fn test_incremental_multiple_files_changed_simultaneously() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction alpha(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction beta(): int { return 2; }\n"),
        ("src/c.php", "<?php\nfunction gamma(): int { return alpha() + beta(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    // Change both a.php and b.php at the same time
    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction alpha(): string { return 'a'; }\n".to_vec()));
    db.update(FileId::new(b"src/b.php"), Cow::Owned(b"<?php\nfunction beta(): string { return 'b'; }\n".to_vec()));

    service.update_database(db.read_only());
    let incremental =
        service.analyze_incremental(None).expect("Incremental analysis after multiple simultaneous changes failed");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis after multiple simultaneous changes failed");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Multiple simultaneous changes: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_parse_error_recovery() {
    let mut db = make_database(vec![("src/a.php", "<?php\nfunction valid(): int { return 1; }\n")]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction broken( { return 1; }\n".to_vec()));
    service.update_database(db.read_only());
    let with_error = service.analyze_incremental(None).expect("Incremental analysis failed.");

    // Should have at least one parse error
    assert!(!with_error.issues.is_empty(), "Parse error should produce at least one issue");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction valid(): int { return 1; }\n".to_vec()));
    service.update_database(db.read_only());
    let fixed = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&fixed.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After parse error recovery: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_symbol_added_to_existing_file() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction first(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction caller(): int { return first(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(
        FileId::new(b"src/a.php"),
        Cow::Owned(
            b"<?php\nfunction first(): int { return 1; }\nfunction second(): string { return 'two'; }\n".to_vec(),
        ),
    );
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After symbol addition: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_symbol_removed_from_existing_file() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction first(): int { return 1; }\nfunction second(): string { return 'two'; }\n"),
        ("src/b.php", "<?php\nfunction caller(): int { return first(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction first(): int { return 1; }\n".to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "After symbol removal: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_rapid_edit_cycles_stress() {
    let base_a = "<?php\nfunction compute(int $x): int { return $x * 2; }\n";

    let mut db = make_database(vec![
        ("src/a.php", base_a),
        ("src/b.php", "<?php\nfunction use_compute(): int { return compute(5); }\n"),
        ("src/c.php", "<?php\nfunction chain(): int { return compute(use_compute()); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let edits = [
        "<?php\nfunction compute(int $x): int { return $x * 3; }\n",
        "<?php\nfunction compute(int $x): int { return $x + 1; }\n",
        "<?php\nfunction compute(int $x): string { return (string)$x; }\n",
        base_a,
        "<?php\nfunction compute(int $x): int { return $x * 2; }\nfunction helper(): int { return 0; }\n",
        "<?php\nfunction compute(int $x): int { return $x * 2; }\nfunction helper(): string { return ''; }\n",
        base_a,
        "<?php\nfunction compute(string $x): int { return (int)$x * 2; }\n",
        base_a,
        "<?php\n",
    ];

    for (i, edit) in edits.iter().enumerate() {
        db.update(FileId::new(b"src/a.php"), Cow::Owned(edit.as_bytes().to_vec()));
        service.update_database(db.read_only());
        let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

        let mut fresh_service = make_service(&db);
        let full = fresh_service.analyze().expect("Full analysis failed.");

        let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
        assert!(
            only_incr.is_empty() && only_full.is_empty(),
            "Rapid edit cycle {}: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}",
            i + 1
        );
    }
}

#[test]
fn test_incremental_all_files_changed() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction a(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction b(): int { return 2; }\n"),
        ("src/c.php", "<?php\nfunction c(): int { return a() + b(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction a(): string { return 'a'; }\n".to_vec()));
    db.update(FileId::new(b"src/b.php"), Cow::Owned(b"<?php\nfunction b(): string { return 'b'; }\n".to_vec()));
    db.update(FileId::new(b"src/c.php"), Cow::Owned(b"<?php\nfunction c(): string { return a() . b(); }\n".to_vec()));

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "All files changed: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_file_replaced_entirely() {
    let mut db = make_database(vec![
        ("src/a.php", "<?php\nfunction old_func(): int { return 1; }\n"),
        ("src/b.php", "<?php\nfunction caller(): int { return old_func(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(
        FileId::new(b"src/a.php"),
        Cow::Owned(b"<?php\nclass NewClass {\n    public function method(): string { return 'hello'; }\n}\n".to_vec()),
    );

    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "File replaced entirely: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

#[test]
fn test_incremental_empty_to_nonempty_and_back() {
    let mut db = make_database(vec![("src/a.php", "<?php\n"), ("src/b.php", "<?php\nfunction user(): void {}\n")]);

    let mut service = make_service(&db);
    let initial = service.analyze().expect("Full analysis failed.");

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction new_thing(): int { return 42; }\n".to_vec()));
    service.update_database(db.read_only());
    let with_content = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full_with = fresh_service.analyze().expect("Full analysis failed.");
    let (only_incr, only_full) = diff_issues(&with_content.issues, &full_with.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Empty to nonempty: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\n".to_vec()));
    service.update_database(db.read_only());
    let back_to_empty = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service2 = make_service(&db);
    let full_empty = fresh_service2.analyze().expect("Full analysis failed.");
    let (only_incr, only_full) = diff_issues(&back_to_empty.issues, &full_empty.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Back to empty: incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    assert_eq!(
        initial.issues.len(),
        back_to_empty.issues.len(),
        "After reverting to empty, issue count should match initial"
    );
}

#[test]
fn test_memory_stability_body_only_edits() {
    let original =
        "<?php\nclass Greeter {\n    public function greet(string $name): string { return 'Hello ' . $name; }\n}\n";

    let mut db = make_database(vec![
        ("src/greeter.php", original),
        ("src/main.php", "<?php\nfunction main(): void { echo (new Greeter())->greet('world'); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let baseline_refs = service.symbol_references().total_map_entries();
    let baseline_files = service.tracked_file_count();

    for i in 0..50 {
        let edited = format!(
            "<?php\nclass Greeter {{\n    public function greet(string $name): string {{ return 'Hi #{} ' . $name; }}\n}}\n",
            i
        );
        db.update(FileId::new(b"src/greeter.php"), Cow::Owned(edited.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        db.update(FileId::new(b"src/greeter.php"), Cow::Owned(original.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
    }

    let final_refs = service.symbol_references().total_map_entries();
    let final_files = service.tracked_file_count();

    assert_eq!(
        baseline_files, final_files,
        "File count should remain stable: baseline={}, final={}",
        baseline_files, final_files
    );

    let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();
    assert!(
        diff <= 5,
        "Reference entries should remain stable across body-only edit cycles.\n  Baseline: {}\n  After 100 cycles: {}\n  Growth: {}",
        baseline_refs,
        final_refs,
        diff
    );
}

#[test]
fn test_memory_stability_signature_edits() {
    let original = "<?php\nfunction compute(): int { return 42; }\n";

    let mut db = make_database(vec![
        ("src/compute.php", original),
        ("src/caller.php", "<?php\nfunction caller(): int { return compute(); }\n"),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let baseline_refs = service.symbol_references().total_map_entries();

    for i in 0..30 {
        let edited = format!("<?php\nfunction compute(): string {{ return 'value_{}'; }}\n", i);
        db.update(FileId::new(b"src/compute.php"), Cow::Owned(edited.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        db.update(FileId::new(b"src/compute.php"), Cow::Owned(original.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
    }

    let final_refs = service.symbol_references().total_map_entries();
    let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();

    assert!(
        diff <= 5,
        "Reference entries should remain stable across signature edit cycles.\n  Baseline: {}\n  After 60 cycles: {}\n  Growth: {}",
        baseline_refs,
        final_refs,
        diff
    );
}

#[test]
fn test_memory_stability_mixed_edits() {
    let base = "<?php\nfunction alpha(): int { return 1; }\n";

    let mut db =
        make_database(vec![("src/a.php", base), ("src/b.php", "<?php\nfunction beta(): int { return alpha(); }\n")]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let baseline_refs = service.symbol_references().total_map_entries();
    let baseline_files = service.tracked_file_count();

    for i in 0..20 {
        let body_edit = format!("<?php\nfunction alpha(): int {{ return {}; }}\n", i);
        db.update(FileId::new(b"src/a.php"), Cow::Owned(body_edit.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(b"<?php\nfunction alpha(): string { return 'x'; }\n".to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        db.update(
            FileId::new(b"src/a.php"),
            Cow::Owned(b"<?php\nfunction alpha(): string { return 'x'; }\nfunction extra(): void {}\n".to_vec()),
        );
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        db.update(FileId::new(b"src/a.php"), Cow::Owned(base.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");
    }

    let final_refs = service.symbol_references().total_map_entries();
    let final_files = service.tracked_file_count();

    assert_eq!(baseline_files, final_files, "File count drift");
    let diff = (final_refs as i64 - baseline_refs as i64).unsigned_abs();
    assert!(
        diff <= 5,
        "Reference entries should remain stable across mixed edit cycles.\n  Baseline: {}\n  After 80 cycles: {}\n  Growth: {}",
        baseline_refs,
        final_refs,
        diff
    );
}

/// Regression test for https://github.com/carthage-software/mago/issues/1178
///
/// Editing an unrelated file (body-only change) must not lose codebase-level
/// issues from other files (e.g. incompatible return types from class hierarchy).
#[test]
fn test_incremental_body_only_unrelated_file_preserves_codebase_issues() {
    let base =
        concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'hello'; }\n", "}\n",);
    let child = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "}\n",
    );
    let unrelated =
        concat!("<?php\n", "class Unrelated {\n", "    public function greet(): string { return 'hello'; }\n", "}\n",);

    let mut db =
        make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated)]);

    let mut service = make_service(&db);
    let initial = service.analyze().expect("Full analysis failed.");

    // Sanity: initial analysis should have at least one issue (incompatible return type).
    let mut fresh_service = make_service(&db);
    let full_initial = fresh_service.analyze().expect("Full analysis failed.");
    assert_eq!(initial.issues.len(), full_initial.issues.len());

    // Body-only change to an unrelated file.
    let unrelated_v2 =
        concat!("<?php\n", "class Unrelated {\n", "    public function greet(): string { return 'hi'; }\n", "}\n",);
    db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service2 = make_service(&db);
    let full = fresh_service2.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Body-only change to unrelated file lost codebase issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

/// Regression test for https://github.com/carthage-software/mago/issues/1176
///
/// Editing a file with codebase-level issues (body-only change) must preserve
/// those codebase-level issues and not lose them after re-population.
#[test]
fn test_incremental_body_only_same_file_preserves_codebase_issues() {
    let base = concat!(
        "<?php\n",
        "class Base {\n",
        "    public function process(int $id): string { return 'hello'; }\n",
        "}\n",
    );
    let child = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(int $id): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    // Body-only change to Child.php (modify method body, keep signature).
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(int $id): float { return 2.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Body-only change to file with codebase issues lost them.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

/// A comment hides no issue: the codebase-level issue an `@mago-expect` comment names stays reported, on the first
/// run and on later incremental runs.
#[test]
fn test_a_mago_expect_comment_hides_no_codebase_issue() {
    let child = concat!(
        "<?php\n",
        "class Base {}\n",
        "// @mago-expect analysis:invalid-extends-tag\n",
        "/** @extends Missing<int> */\n",
        "final class Child extends Base {}\n",
    );
    let unrelated = "<?php\nfunction greet(): string { return 'hello'; }\n";
    let mut db = make_database(vec![("src/Child.php", child), ("src/Unrelated.php", unrelated)]);
    let reported = |issues: &IssueCollection| {
        issues
            .iter()
            .filter_map(|issue| issue.code.clone())
            .filter(|code| code == "invalid-extends-tag")
            .collect::<Vec<_>>()
    };

    let mut service = make_service(&db);
    let initial = service.analyze().expect("Full analysis failed.");
    assert_eq!(reported(&initial.issues), ["invalid-extends-tag"]);

    db.update(
        FileId::new(b"src/Unrelated.php"),
        Cow::Owned(b"<?php\nfunction greet(): string { return 'hi'; }\n".to_vec()),
    );
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(reported(&incremental.issues), ["invalid-extends-tag"]);
}

/// Regression test: signature change in one file must preserve codebase-level
/// issues in other files that are not affected by the change.
#[test]
fn test_incremental_signature_change_preserves_unaffected_codebase_issues() {
    let base =
        concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'hello'; }\n", "}\n",);
    let child = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "}\n",
    );
    // Independent class in a separate file - signature change here should
    // not affect the codebase issues for Base/Child hierarchy.
    let other = concat!("<?php\n", "class Other {\n", "    public function compute(): int { return 42; }\n", "}\n",);
    let user = concat!(
        "<?php\n",
        "class OtherUser {\n",
        "    public function run(): int { return (new Other())->compute(); }\n",
        "}\n",
    );

    let mut db = make_database(vec![
        ("src/Base.php", base),
        ("src/Child.php", child),
        ("src/Other.php", other),
        ("src/OtherUser.php", user),
    ]);

    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    // Signature change to Other.php (unrelated to Base/Child hierarchy).
    let other_v2 =
        concat!("<?php\n", "class Other {\n", "    public function compute(): string { return 'hello'; }\n", "}\n",);
    db.update(FileId::new(b"src/Other.php"), Cow::Owned(other_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Signature change in unrelated file lost codebase issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

/// Regression test: body-only change in a child class must re-populate its metadata
/// so the analyzer can still detect incompatible return types, undefined method calls, etc.
#[test]
fn test_incremental_body_only_change_in_child_class_preserves_analysis() {
    let base =
        concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'base'; }\n", "}\n",);
    let child_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_service(&db);
    let initial = service.analyze().expect("Full analysis failed.");

    // Body-only change: add a statement inside the method body.
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { echo 'hi'; return 1.0; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Body-only change in child class lost analysis issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );

    // Ensure we didn't lose issues compared to initial analysis
    // (the incompatible-return-type should still be present).
    assert!(
        incremental.issues.len() >= initial.issues.len(),
        "Body-only change reduced issue count from {} to {}",
        initial.issues.len(),
        incremental.issues.len()
    );
}

/// Regression test: signature change (adding #[Override]) must not lose unrelated
/// per-file analyzer issues like unused-method.
#[test]
fn test_incremental_signature_change_override_preserves_unused_method() {
    let base =
        concat!("<?php\n", "class Base {\n", "    public function process(): string { return 'base'; }\n", "}\n",);
    let child_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_service(&db);
    service.analyze().expect("Initial analysis failed.");

    // Signature change: add #[Override] attribute.
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    #[\\Override] public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let incremental = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh_service = make_service(&db);
    let full = fresh_service.analyze().expect("Full analysis failed.");

    let (only_incr, only_full) = diff_issues(&incremental.issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "Signature change (add Override) lost issues.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

fn make_service_with_settings(db: &Database<'_>, settings: Settings) -> IncrementalAnalysisService {
    IncrementalAnalysisService::new(
        db.read_only(),
        Default::default,
        settings,
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work()
}

/// Regression test: body-only change followed by signature change must not lose issues.
/// This reproduces the exact user scenario: first add `$this->something()` (body-only),
/// then add `#[Override]` (signature change).
#[test]
fn test_incremental_body_then_signature_change_preserves_all_issues() {
    let settings =
        Settings { check_missing_override: true, find_unused_parameters: true, diff: true, ..Default::default() };

    let base = concat!(
        "<?php\n",
        "class Base {\n",
        "    public function process(int $id): string { return 'base'; }\n",
        "}\n",
    );
    let child_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(int $id): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_service_with_settings(&db, settings.clone());
    service.analyze().expect("Initial analysis failed.");

    // Cycle 1: body-only change - add $this->something() call.
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(int $id): float { $this->something(); return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let cycle1 = service.analyze_incremental(None).expect("Incremental analysis failed.");

    let mut fresh1 = make_service_with_settings(&db, settings.clone());
    let full1 = fresh1.analyze().expect("Full analysis failed.");
    let (only_incr1, only_full1) = diff_issues(&cycle1.issues, &full1.issues);
    assert!(
        only_incr1.is_empty() && only_full1.is_empty(),
        "Cycle 1 (body-only) mismatch.\n  Only in incremental: {only_incr1:?}\n  Only in full: {only_full1:?}"
    );

    // Cycle 2: signature change - add #[Override] attribute.
    let child_v3 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    #[\\Override] public function process(int $id): float { $this->something(); return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v3.as_bytes().to_vec()));
    service.update_database(db.read_only());
    let child_id = FileId::new(b"src/Child.php");
    let cycle2 = service
        .analyze_incremental(Some(&[child_id]))
        .expect("Incremental analysis failed after signature change following body-only change.");

    let mut fresh2 = make_service_with_settings(&db, settings);
    let full2 = fresh2.analyze().expect("Full analysis failed.");

    let (only_incr2, only_full2) = diff_issues(&cycle2.issues, &full2.issues);
    assert!(
        only_incr2.is_empty() && only_full2.is_empty(),
        "Cycle 2 (signature change after body-only) mismatch.\n  Only in incremental: {only_incr2:?}\n  Only in full: {only_full2:?}"
    );
}

fn watch_settings() -> Settings {
    Settings {
        diff: true,
        find_unused_definitions: true,
        find_unused_parameters: true,
        check_missing_override: true,
        ..Default::default()
    }
}

fn make_watch_service(db: &Database<'_>) -> IncrementalAnalysisService {
    make_service_with_settings(db, watch_settings())
}

fn prelude() -> (CodebaseMetadata, SymbolReferences) {
    let mago_prelude::Prelude { metadata, symbol_references, .. } = crate::PRELUDE.clone();

    (metadata, symbol_references)
}

/// A watch service over the prelude, which declares the standard library's marks and engine functions.
fn make_library_watch_service(db: &Database<'_>) -> IncrementalAnalysisService {
    IncrementalAnalysisService::new(
        db.read_only(),
        prelude,
        watch_settings(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work()
}

/// Compare incremental analysis against a fresh full analysis.
/// Panics with a detailed diff if they disagree.
fn assert_matches_full(service: &IncrementalAnalysisService, db: &Database<'_>, context: &str) {
    assert_matches_full_with(service, db, context, make_watch_service);
}

/// Compare incremental analysis against a fresh full analysis of a service `make` builds.
fn assert_matches_full_with(
    service: &IncrementalAnalysisService,
    db: &Database<'_>,
    context: &str,
    make: fn(&Database<'_>) -> IncrementalAnalysisService,
) {
    let incremental_issues = service.last_issues().expect("the service holds an analysis");
    let mut fresh = make(db);
    let full = fresh.analyze().expect("Full analysis failed.");
    let (only_incr, only_full) = diff_issues(&incremental_issues, &full.issues);
    assert!(
        only_incr.is_empty() && only_full.is_empty(),
        "[{context}] incremental != full.\n  Only in incremental: {only_incr:?}\n  Only in full: {only_full:?}"
    );
}

/// A class alias whose target changes, that is removed, or that is added again re-analyzes the file that declares
/// it and each file that names it, and leaves the other files as they were.
#[test]
fn test_watch_class_alias_target_changes() {
    let real = concat!(
        "<?php\n",
        "class First { public function value(): int { return 1; } }\n",
        "class Second { public function value(): string { return ''; } }\n",
    );
    let alias = |target: &str| format!("<?php\nclass_alias({target}::class, Alias::class);\n");
    let consumer = concat!(
        "<?php\n",
        "function consume(Alias $value): int { return $value->value(); }\n",
        "consume(new First());\n",
    );
    let other = "<?php\nfunction other(): int { return 1; }\n";
    let alias_id = FileId::new(b"src/Alias.php");
    let rechecked = HashSet::from_iter([alias_id, FileId::new(b"src/Consumer.php")]);

    let mut db = make_database(vec![
        ("src/Real.php", real),
        ("src/Alias.php", alias("First").as_str()),
        ("src/Consumer.php", consumer),
        ("src/Other.php", other),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial class alias");

    for (contents, context) in [
        (alias("Second"), "changed class alias target"),
        ("<?php\n".to_owned(), "removed class alias"),
        (alias("First"), "the class alias is added again"),
    ] {
        db.update(alias_id, Cow::Owned(contents.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_eq!(service.work().analyzed_files, rechecked, "{context}");
        assert_matches_full(&service, &db, context);
    }
}

/// A body edit changes what every caller's body reaches, so the warm run re-analyzes only the edited file and
/// the solve over every cached summary reports the law in the unchanged file, which reaches the edit through a
/// method.
#[test]
fn test_watch_body_edit_reaches_an_unchanged_files_law() {
    let order = |price: &str| {
        format!(
            "namespace App;\n\nimport Acme.Chrono;\n\npublic class Order\n{{\n    public int price() => {price};\n}}\n"
        )
    };
    let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
    let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
    let now = "<?php\nnamespace Acme\\Chrono;\nfunction now(): int { return time(); }\n";
    let order_id = FileId::new(b"src/Order.sharp");
    let mut db = make_database(vec![
        ("src/Order.sharp", order("1").as_str()),
        ("src/Cart.sharp", cart),
        ("src/Clock.sharp", clock),
        ("src/Acme/Chrono/now.php", now),
    ]);
    let impure_laws = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("impure-law"))
            .map(|issue| issue.message.clone())
            .collect::<Vec<_>>()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(impure_laws(&service), Vec::<String>::new());

    db.update(order_id, Cow::Owned(order("Chrono.now()").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
    assert_eq!(
        impure_laws(&service),
        [
            "Law `totaled` reaches `Order.price`, which calls `Chrono.now` with the effect `Clock`. Laws hold only over pure code."
        ]
    );
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([order_id]));
    assert_matches_full(&service, &db, "Order.price calls now");

    db.update(order_id, Cow::Owned(order("1").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
    assert_eq!(impure_laws(&service), Vec::<String>::new());
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([order_id]));
    assert_matches_full(&service, &db, "Order.price returns 1 again");
}

/// A law check after an edit checks only the laws whose reach the edit analyzed again: an edit no law reaches keeps
/// the last check's refusals with no walk of the reach, and an edit a law reaches gives the refusal a service that
/// analyzed from scratch gives.
#[test]
fn a_law_check_after_an_edit_checks_only_the_laws_it_reaches() {
    let order =
        |price: &str| format!("namespace App;\n\npublic class Order\n{{\n    public int price() => {price};\n}}\n");
    let other =
        |value: &str| format!("namespace App;\n\npublic class Other\n{{\n    public int value() => {value};\n}}\n");
    let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
    let order_id = FileId::new(b"src/Order.sharp");
    let other_id = FileId::new(b"src/Other.sharp");
    let mut db = make_database(vec![
        ("src/Order.sharp", order("1").as_str()),
        ("src/Cart.sharp", cart),
        ("src/Other.sharp", other("1").as_str()),
    ]);
    let refusals = |service: &mut IncrementalAnalysisService| {
        let mut messages: Vec<String> = service
            .law_refusals(|_| true, |translations, _, errored| Ok(mago_sharp_lean::refusals(&translations, errored)))
            .expect("the laws are checked")
            .into_values()
            .flatten()
            .map(|issue| issue.message)
            .collect();
        messages.sort_unstable();
        messages
    };
    let walks = |service: &IncrementalAnalysisService| service.work().reach_walks;

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let first = refusals(&mut service);

    db.update(other_id, Cow::Owned(other("2").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[other_id])).expect("Incremental analysis failed.");
    assert_eq!(refusals(&mut service), first);
    assert_eq!(walks(&service), 1, "the law checks' walks of the reach");

    db.update(order_id, Cow::Owned(order("\"one\"").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
    let mut fresh = make_watch_service(&db);
    fresh.analyze().expect("Fresh analysis failed.");
    let from_scratch = refusals(&mut fresh);
    assert_ne!(from_scratch, first, "the edit gives the law a refusal");
    assert_eq!(refusals(&mut service), from_scratch);
}

/// A member named by an expression, as `this.payments.{"fee"}`, is a parse refusal, so its read reaches no member of
/// the effect class, and a law on a later line that reaches the getter adds nothing beside the refusal.
#[test]
fn test_a_member_named_by_an_expression_gives_a_law_no_effect() {
    let payments =
        "namespace App;\n\npublic effect abstract class Payments\n{\n    public abstract int fee { get; }\n}\n";
    let checkout = "namespace App;\n\npublic class Checkout\n{\n    public Checkout(private Payments payments) { }\n\n    public int total => this.payments.{\"fee\"};\n\n    law totaled(Checkout checkout) => checkout.total > 0;\n}\n";
    let db = make_database(vec![("src/Payments.sharp", payments), ("src/Checkout.sharp", checkout)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let codes: Vec<_> = service
        .last_issues()
        .expect("the service holds an analysis")
        .iter()
        .filter_map(|issue| issue.code.clone())
        .collect();
    assert_eq!(codes, ["parse"]);
}

/// Spec section 5's too-wide warning reads the uses of every file, so a use another namespace's file adds or drops
/// changes the warning in the member's file, which the warm run does not analyze again.
#[test]
fn test_watch_a_use_in_another_file_decides_the_too_wide_warning() {
    let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";
    let page = |body: &str| {
        format!(
            "namespace App.Web;\n\nimport App.Shop.Cart;\n\nclass Page\n{{\n    public int show(Cart cart) => {body};\n}}\n"
        )
    };
    let page_id = FileId::new(b"src/Web/Page.sharp");
    // The warning runs in a project, whose files the loader marks from its composer.json.
    let mut db = make_database(vec![]);
    for (name, contents) in [("src/Shop/Cart.sharp", cart.to_owned()), ("src/Web/Page.sharp", page("0"))] {
        let mut file =
            File::new(Cow::Owned(name.as_bytes().to_vec()), FileType::Host, None, Cow::Owned(contents.into_bytes()));
        file.is_project = true;
        db.add(file);
    }
    let too_wide = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
            .map(|issue| issue.message.clone())
            .collect::<Vec<_>>()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(too_wide(&service), ["`Cart.total` is public, and nothing outside `Cart` uses it."]);

    db.update(page_id, Cow::Owned(page("cart.total()").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[page_id])).expect("Incremental analysis failed.");
    assert_eq!(too_wide(&service), Vec::<String>::new());
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([page_id]));
    assert_matches_full(&service, &db, "Page calls Cart.total");

    // The skipped user's use still counts when only the member's file is analyzed again.
    let cart_id = FileId::new(b"src/Shop/Cart.sharp");
    db.update(cart_id, Cow::Owned(cart.replace("=> 1", "=> 2").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[cart_id])).expect("Incremental analysis failed.");
    assert_eq!(too_wide(&service), Vec::<String>::new());
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([cart_id]));
    assert_matches_full(&service, &db, "Cart.total returns 2");

    db.update(page_id, Cow::Owned(page("0").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[page_id])).expect("Incremental analysis failed.");
    assert_eq!(too_wide(&service), ["`Cart.total` is public, and nothing outside `Cart` uses it."]);
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([page_id]));
    assert_matches_full(&service, &db, "Page no longer calls Cart.total");
}

/// A body records the effects its `extern` declarations list, so an edit of a declaration changes the summaries
/// of every file that calls what it declares: the watch analyzes again the file of the declaration, the file of
/// what it declares and each file that calls it, and leaves the other files as they were.
#[test]
fn test_watch_extern_edit_reaches_every_caller() {
    let clock = |uses: &str| format!("namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now{uses};\n");
    let report =
        "namespace App;\n\nimport Acme.Chrono;\n\npublic class Report\n{\n    law stamped() => Chrono.now() > 0;\n}\n";
    let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
    let clock_id = FileId::new(b"src/Clock.sharp");
    let mut db = make_database(vec![
        ("src/Clock.sharp", clock("").as_str()),
        ("src/Report.sharp", report),
        ("src/Acme/Chrono/now.php", now),
        ("src/Other.sharp", "namespace App;\n\npublic class Other\n{\n}\n"),
    ]);
    let rechecked =
        HashSet::from_iter([clock_id, FileId::new(b"src/Report.sharp"), FileId::new(b"src/Acme/Chrono/now.php")]);
    let impure_laws = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("impure-law"))
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(impure_laws(&service), 0);

    db.update(clock_id, Cow::Owned(clock(" uses Clock").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[clock_id])).expect("Incremental analysis failed.");
    assert_eq!(impure_laws(&service), 1);
    assert_eq!(service.work().analyzed_files, rechecked, "now uses Clock");
    assert_matches_full(&service, &db, "now uses Clock");

    db.update(clock_id, Cow::Owned(clock("").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[clock_id])).expect("Incremental analysis failed.");
    assert_eq!(impure_laws(&service), 0);
    assert_eq!(service.work().analyzed_files, rechecked, "now is pure again");
    assert_matches_full(&service, &db, "now is pure again");
}

/// Spec section 32: a module's check reads the modules of other folders, so an edit, a deletion or an addition of
/// a module makes the warm run check every module again. `app/Shop/Module.sharp` binds the singleton `Panel` of
/// `App.Shop.Admin`, whose `Mailer` comes from `App.Shop.Admin`'s module when it binds one and else from
/// `App.Shop`'s scoped `Mailer`.
#[test]
fn test_watch_module_edit_deletion_or_addition_checks_every_module_again() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let panel = "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
    let shop = "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport App.Shop.Admin.Panel;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n    singleton Panel = Panel;\n}\n";
    let admin = |lifetime: &str| {
        format!(
            "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n    {lifetime} Mailer = SmtpMailer;\n}}\n"
        )
    };
    let admin_id = FileId::new(b"app/Shop/Admin/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Shop/Admin/Panel.sharp", panel),
        ("app/Shop/Module.sharp", shop),
        ("app/Shop/Admin/Module.sharp", admin("singleton").as_str()),
    ]);
    let captive = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("captive-service"))
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(captive(&service), 0);

    db.update(admin_id, Cow::Owned(admin("scoped").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[admin_id])).expect("Incremental analysis failed.");
    assert_eq!(captive(&service), 1, "the edited module binds a scoped Mailer");
    assert_matches_full(&service, &db, "the Admin module binds a scoped Mailer");

    db.update(admin_id, Cow::Owned(admin("singleton").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[admin_id])).expect("Incremental analysis failed.");
    assert_eq!(captive(&service), 0, "the edited module binds a singleton Mailer again");

    db.delete(admin_id);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(captive(&service), 1, "Panel takes App.Shop's scoped Mailer");
    assert_matches_full(&service, &db, "the Admin module is deleted");

    db.add(File::new(
        Cow::Owned(b"app/Shop/Admin/Module.sharp".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(admin("singleton").into_bytes()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(captive(&service), 0, "the added module binds a singleton Mailer");
    assert_matches_full(&service, &db, "the Admin module is added again");
}

/// A newline appended to a module file leaves its module as it was, so the watch rechecks that file alone.
#[test]
fn test_watch_a_newline_in_a_module_file_rechecks_that_file_alone() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
    let shop = "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n}\n";
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Shop/Panel.sharp", panel),
        ("app/Shop/Module.sharp", shop),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(shop_id, Cow::Owned(format!("{shop}\n").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([shop_id]));
    assert_matches_full(&service, &db, "a newline is appended to the Shop module");
}

/// A blank line above a module moves it and changes nothing it says, so the watch rechecks the module's file and the
/// files whose errors name a place in it, and every error stands where a full check puts it.
#[test]
fn test_watch_a_blank_line_above_a_module_rechecks_no_file_that_names_no_place_in_it() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
    let label = "namespace App.Shop;\n\npublic class Label\n{\n    public string name() => \"label\";\n}\n";
    let shop = "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n    singleton Panel = Panel;\n}\n";
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Shop/Panel.sharp", panel),
        ("app/Shop/Label.sharp", label),
        ("app/Shop/Module.sharp", shop),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let issues = service.last_issues().expect("the service holds an analysis");
    assert!(issues.iter().any(|issue| issue.code.as_deref() == Some("captive-service")), "{issues:#?}");

    db.update(shop_id, Cow::Owned(format!("\n{shop}").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");
    let analyzed = &service.work().analyzed_files;
    assert!(!analyzed.contains(&FileId::new(b"app/Shop/Label.sharp")), "{analyzed:?}");
    assert_matches_full(&service, &db, "a blank line is added above the Shop module");
}

/// An imports line added to a module re-analyzes the files of the module's namespace and every module file, and
/// leaves the other namespaces' files as they were.
#[test]
fn test_watch_an_imports_line_added_to_a_module_rechecks_its_namespace_and_the_module_files() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n";
    let shop = |imports: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n{imports}    scoped Mailer = SmtpMailer;\n}}\n"
        )
    };
    let mail = "namespace App.Mail;\n\nmodule\n{\n}\n";
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Mail/Module.sharp", mail),
        ("app/Shop/Panel.sharp", panel),
        ("app/Shop/Module.sharp", shop("").as_str()),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let before = service.last_issues().expect("the service holds an analysis");

    db.update(shop_id, Cow::Owned(shop("    imports App.Billing;\n").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

    assert_ne!(
        diff_issues(&service.last_issues().expect("the service holds an analysis"), &before),
        (Vec::new(), Vec::new()),
        "the edit changes what Panel reports"
    );
    assert_eq!(
        service.work().analyzed_files,
        HashSet::from_iter([shop_id, FileId::new(b"app/Shop/Panel.sharp"), FileId::new(b"app/Mail/Module.sharp")])
    );
    assert_matches_full(&service, &db, "the Shop module gains an imports line");
}

/// A binding whose lifetime changes re-analyzes the files that ask for its service and every module file, and no other
/// file of the module's namespace.
#[test]
fn test_watch_a_binding_s_new_lifetime_rechecks_the_files_that_ask_for_it_and_the_module_files() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let panel = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n\n    public void main()\n    {\n    }\n}\n";
    let shop = |lifetime: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n    {lifetime} Mailer = SmtpMailer;\n}}\n"
        )
    };
    let label = "namespace App.Shop;\n\npublic class Label\n{\n}\n";
    let mail = "namespace App.Mail;\n\nmodule\n{\n}\n";
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Mail/Module.sharp", mail),
        ("app/Shop/Panel.sharp", panel),
        ("app/Shop/Label.sharp", label),
        ("app/Shop/Module.sharp", shop("scoped").as_str()),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(shop_id, Cow::Owned(shop("transient").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

    assert_eq!(
        service.work().analyzed_files,
        HashSet::from_iter([shop_id, FileId::new(b"app/Shop/Panel.sharp"), FileId::new(b"app/Mail/Module.sharp")])
    );
    assert_matches_full(&service, &db, "the Shop module's binding becomes transient");
}

/// A binding added for a service a file asked for and got none of re-analyzes that file, so its error goes, and no
/// file that never asked.
#[test]
fn test_watch_a_binding_added_for_a_missing_service_rechecks_the_file_that_asked() {
    let mailer = "namespace App.Mail;\n\npublic interface Mailer\n{\n}\n";
    let smtp = "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n";
    let job = "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Job\n{\n    public Job(private Mailer mailer) { }\n\n    public void main()\n    {\n    }\n}\n";
    let label = "namespace App.Shop;\n\npublic class Label\n{\n}\n";
    let shop = |bindings: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{{\n{bindings}}}\n"
        )
    };
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Mail/Mailer.sharp", mailer),
        ("app/Mail/SmtpMailer.sharp", smtp),
        ("app/Shop/Job.sharp", job),
        ("app/Shop/Label.sharp", label),
        ("app/Shop/Module.sharp", shop("").as_str()),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let before = service.last_issues().expect("the service holds an analysis");

    db.update(shop_id, Cow::Owned(shop("    scoped Mailer = SmtpMailer;\n").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

    assert_ne!(
        diff_issues(&service.last_issues().expect("the service holds an analysis"), &before),
        (Vec::new(), Vec::new()),
        "the binding takes Job's error away"
    );
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([shop_id, FileId::new(b"app/Shop/Job.sharp")]));
    assert_matches_full(&service, &db, "the Shop module binds the Mailer Job asked for");
}

/// A binding added for a class plain PHP hands a file makes that file refuse it, so the file runs again.
#[test]
fn test_watch_a_binding_added_for_a_class_plain_php_returns_rechecks_the_file_that_gets_it() {
    let desk = "namespace App.Shop;\n\npublic class Desk\n{\n}\n";
    let front = "namespace App.Shop;\n\nimport Acme.Factory;\n\npublic class Front\n{\n    public Desk desk() => Factory.desk();\n}\n";
    let stubs = "namespace App.Stubs;\n\nimport Acme.Factory;\n\nextern Factory.desk uses none;\n";
    let factory = "<?php\n\nnamespace Acme;\n\nfinal class Factory\n{\n    public static function desk(): \\App\\Shop\\Desk\n    {\n        return new \\App\\Shop\\Desk();\n    }\n}\n";
    let shop = |bindings: &str| format!("namespace App.Shop;\n\nmodule\n{{\n{bindings}}}\n");
    let shop_id = FileId::new(b"app/Shop/Module.sharp");
    let mut db = make_database(vec![
        ("app/Shop/Desk.sharp", desk),
        ("app/Shop/Front.sharp", front),
        ("app/Stubs/Factory.sharp", stubs),
        ("src/Factory.php", factory),
        ("app/Shop/Module.sharp", shop("").as_str()),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(shop_id, Cow::Owned(shop("    singleton Desk = Desk;\n").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[shop_id])).expect("Incremental analysis failed.");

    let issues = service.last_issues().expect("the service holds an analysis");
    assert!(issues.iter().any(|issue| issue.message.contains("is bound in")), "{issues:#?}");
    assert_matches_full(&service, &db, "the Shop module binds the Desk plain PHP returns");
}

/// Spec section 32: a class runs the tests it inherits, so a save that adds or removes a `[Test]` method of a base class
/// adds or removes the test of each class that extends it.
#[test]
fn test_watch_a_base_class_s_new_test_is_a_test_of_the_class_that_extends_it() {
    let base = |members: &str| {
        format!("namespace App;\n\nimport Sharp.Testing.Test;\n\npublic abstract class Base\n{{\n{members}}}\n")
    };
    let prices = "namespace App;\n\npublic class PriceTests : Base\n{\n}\n";
    let base_id = FileId::new(b"app/Base.sharp");
    let mut db = make_database(vec![("app/Base.sharp", base("").as_str()), ("app/PriceTests.sharp", prices)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let names = |service: &IncrementalAnalysisService| {
        walk_tests(service.codebase(), service.symbol_references())
            .tests
            .into_iter()
            .map(|test| test.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&service), Vec::<String>::new());

    let added = base("    [Test]\n    public void adds() { }\n");
    for (members, expected) in [(added, vec!["App\\PriceTests::adds".to_owned()]), (base(""), Vec::new())] {
        db.update(base_id, Cow::Owned(members.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[base_id])).expect("Incremental analysis failed.");
        assert_eq!(names(&service), expected);
    }
}

/// A signature edit re-analyzes its file in watch mode, and the methods it did not touch keep what they do.
#[test]
fn test_watch_signature_edit_keeps_the_effects_of_the_files_other_methods() {
    let order = |extra: &str| {
        format!(
            "namespace App;\n\nimport Acme.Chrono;\n\npublic class Order\n{{\n    public int price() => Chrono.now();\n{extra}}}\n"
        )
    };
    let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total() => this.order.price();\n\n    law totaled(Cart cart) => cart.total() > 0;\n}\n";
    let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
    let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
    let order_id = FileId::new(b"src/Order.sharp");
    let mut db = make_database(vec![
        ("src/Order.sharp", order("").as_str()),
        ("src/Cart.sharp", cart),
        ("src/Clock.sharp", clock),
        ("src/Acme/Chrono/now.php", now),
    ]);
    let impure_laws = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("impure-law"))
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(impure_laws(&service), 1);

    db.update(order_id, Cow::Owned(order("\n    public int discount() => 0;\n").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[order_id])).expect("Incremental analysis failed.");
    assert_eq!(impure_laws(&service), 1);
    assert_matches_full(&service, &db, "Order gains discount");
}

/// The standard library's reflection classes, whose `attributes<T>()` and `defaultValue()` read the whole program,
/// and its `Json`, whose `parse<T>()` takes a type argument, reads no attributes and gives a `Result`.
const LIBRARY: [(&str, &str); 12] = [
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ClassMembers.sharp",
        include_str!("../../../../composer/library/Sharp/ClassMembers.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Field.sharp",
        include_str!("../../../../composer/library/Sharp/Field.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Method.sharp",
        include_str!("../../../../composer/library/Sharp/Method.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Parameter.sharp",
        include_str!("../../../../composer/library/Sharp/Parameter.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Property.sharp",
        include_str!("../../../../composer/library/Sharp/Property.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Visibility.sharp",
        include_str!("../../../../composer/library/Sharp/Visibility.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Internal/Builtins.sharp",
        include_str!("../../../../composer/library/Sharp/Internal/Builtins.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Encoding/Json.sharp",
        include_str!("../../../../composer/library/Sharp/Encoding/Json.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Encoding/JsonValue.sharp",
        include_str!("../../../../composer/library/Sharp/Encoding/JsonValue.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Result.sharp",
        include_str!("../../../../composer/library/Sharp/Result.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Error.sharp",
        include_str!("../../../../composer/library/Sharp/Error.sharp"),
    ),
    (
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ParseError.sharp",
        include_str!("../../../../composer/library/Sharp/ParseError.sharp"),
    ),
];

fn incompatible_effects(service: &IncrementalAnalysisService) -> Vec<String> {
    service
        .last_issues()
        .expect("the service holds an analysis")
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("incompatible-effects"))
        .map(|issue| issue.message.clone())
        .collect()
}

fn add_file(db: &mut Database<'static>, name: &str, contents: &str) {
    db.add(File::new(
        Cow::Owned(name.as_bytes().to_vec()),
        FileType::Host,
        None,
        Cow::Owned(contents.as_bytes().to_vec()),
    ));
}

/// A database of `files` and the standard library's classes `LIBRARY` holds, each marked as the standard library's.
fn make_library_database(files: Vec<(&str, &str)>) -> Database<'static> {
    let mut db = make_database(files);
    for (name, contents) in LIBRARY {
        let mut file =
            File::new(Cow::Borrowed(name.as_bytes()), FileType::Host, None, Cow::Borrowed(contents.as_bytes()));
        file.is_standard_library = true;
        db.add(file);
    }

    db
}

/// Spec sections 1 and 25: `attributes<Column>()` of a PHP# attribute class is pure only while no plain PHP class
/// extends `Column`, so a plain PHP descendant added in another file refuses the pure caller in a watch, as a full
/// analysis refuses it, though the caller's file is unchanged. A call that takes a class as its type argument and
/// reads no attributes, as `Json.parse<Order>()`, keeps its file unanalyzed when the class gains a descendant.
#[test]
fn test_watch_a_plain_descendant_of_an_attribute_class_refuses_its_pure_reader() {
    let column = "namespace App;\n\n[Attribute]\npublic class Column\n{\n    public Column(public string name { get; } = \"\") { }\n}\n";
    let ledger = "namespace App;\n\npublic interface Ledger\n{\n    bool marked(Class<Object> type);\n}\n";
    let entry = "namespace App;\n\n[Column(\"entries\")]\npublic class Entry : Ledger\n{\n    public bool marked(Class<Object> type) => type.attributes<Column>().count() > 0;\n}\n";
    let order = "namespace App;\n\npublic class Order\n{\n    public Order(public int id { get; }) { }\n}\n";
    let orders = "namespace App;\n\nimport Sharp.Encoding.Json;\n\npublic class Orders\n{\n    public Order read(string json) => Json.parse<Order>(json).unwrap();\n}\n";
    let loud = "<?php\n\nnamespace Lib;\n\nclass LoudColumn extends \\App\\Column\n{\n    public function __construct()\n    {\n        echo \"loud\\n\";\n        parent::__construct(\"loud\");\n    }\n}\n";
    let big_order = "<?php\n\nnamespace Lib;\n\nclass BigOrder extends \\App\\Order\n{\n}\n";
    let files = [
        ("src/App/Column.sharp", column),
        ("src/App/Ledger.sharp", ledger),
        ("src/App/Entry.sharp", entry),
        ("src/App/Order.sharp", order),
        ("src/App/Orders.sharp", orders),
    ];
    let mut db = make_library_database(files.to_vec());
    let mut service = make_library_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(incompatible_effects(&service), Vec::<String>::new());

    add_file(&mut db, "src/Lib/LoudColumn.php", loud);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(
        incompatible_effects(&service),
        [
            "`Entry.marked` reaches `ClassMembers.attributes`, which may have every effect, so the pure `Ledger.marked` cannot accept it."
        ]
    );
    assert_matches_full_with(&service, &db, "a plain descendant of Column added", make_library_watch_service);

    add_file(&mut db, "src/Lib/BigOrder.php", big_order);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert!(!service.work().analyzed_files.contains(&FileId::new(b"src/App/Orders.sharp")));
    assert_matches_full_with(&service, &db, "a plain descendant of Order added", make_library_watch_service);
}

/// Spec sections 1 and 25: a generic helper that reads `attributes<TAttribute>()` has the effects of the class each
/// call names, so a plain PHP descendant of `Column` added in another file refuses the pure caller of
/// `Marks.marked<Column>(…)` in a watch, as a full analysis refuses it, though neither the helper's file nor the
/// caller's changed.
#[test]
fn test_watch_a_plain_descendant_of_an_attribute_class_refuses_a_generic_helper_s_pure_caller() {
    let column = "namespace App;\n\n[Attribute]\npublic class Column\n{\n    public Column(public string name { get; } = \"\") { }\n}\n";
    let marks = "namespace App;\n\npublic static class Marks\n{\n    public static List<TAttribute> marked<TAttribute : Object>(Method method) => method.attributes<TAttribute>();\n}\n";
    let checker = "namespace App;\n\npublic interface Checker\n{\n    int count(Method method);\n}\n";
    let counted = "namespace App;\n\npublic class Counted : Checker\n{\n    public int count(Method method) => Marks.marked<Column>(method).count();\n}\n";
    let loud = "<?php\n\nnamespace Lib;\n\nclass LoudColumn extends \\App\\Column\n{\n    public function __construct()\n    {\n        echo \"loud\\n\";\n        parent::__construct(\"loud\");\n    }\n}\n";
    let files = [
        ("src/App/Column.sharp", column),
        ("src/App/Marks.sharp", marks),
        ("src/App/Checker.sharp", checker),
        ("src/App/Counted.sharp", counted),
    ];
    let mut db = make_library_database(files.to_vec());
    let mut service = make_library_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(incompatible_effects(&service), Vec::<String>::new());

    add_file(&mut db, "src/Lib/LoudColumn.php", loud);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(
        incompatible_effects(&service),
        [
            "`Counted.count` reaches `Method.attributes`, which may have every effect, so the pure `Checker.count` cannot accept it."
        ]
    );
    assert_matches_full_with(&service, &db, "a plain descendant of Column added", make_library_watch_service);
}

/// Spec section 29: `defaultValue()` has the effects of every initial value the program declares that is not
/// constant, so a static's initial value added in another file that calls `Stamp.now()`, which reads the clock,
/// refuses the pure caller in a watch, as a full analysis refuses it, though the caller's file is unchanged. A
/// constructor has no effects, so the clock read is a static method's.
#[test]
fn test_watch_an_initial_value_with_an_effect_refuses_a_pure_default_reader() {
    let ledger = "namespace App;\n\npublic interface Ledger\n{\n    bool marked(Class<Object> type);\n}\n";
    let values = "namespace App;\n\npublic class Values : Ledger\n{\n    public int count { get; set; } = 0;\n\n    public bool marked(Class<Object> type) => type.properties()[0].defaultValue() is int;\n}\n";
    let stamp = "namespace App;\n\nimport Acme.Chrono;\n\npublic class Stamp\n{\n    public static Stamp now()\n    {\n        Chrono.now();\n\n        return new Stamp();\n    }\n}\n";
    let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
    let now = "<?php\n\nnamespace Acme\\Chrono;\n\nfunction now(): int { return time(); }\n";
    let kept =
        "namespace App;\n\npublic class Kept\n{\n    public static Stamp stamp { get; set; } = Stamp.now();\n}\n";
    let files = [
        ("src/App/Ledger.sharp", ledger),
        ("src/App/Values.sharp", values),
        ("src/App/Stamp.sharp", stamp),
        ("src/App/Stubs/Clock.sharp", clock),
        ("src/Acme/Chrono/now.php", now),
    ];
    let mut db = make_library_database(files.to_vec());
    let mut service = make_library_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(incompatible_effects(&service), Vec::<String>::new());

    add_file(&mut db, "src/App/Kept.sharp", kept);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(
        incompatible_effects(&service),
        [
            "`Values.marked` reaches `Stamp.now`, which calls `Chrono.now` with the effect `Clock`, so the pure `Ledger.marked` cannot accept it."
        ]
    );
    assert_matches_full_with(&service, &db, "an initial value creating a Stamp added", make_library_watch_service);
}

/// A library edit that adds or drops a member a project file calls changes that file's diagnostics, though nothing
/// in the project file changed.
#[test]
fn test_watch_library_member_change_reaches_a_project_caller() {
    let date = |member: &str| {
        format!(
            "namespace Sharp.Time;\n\npublic static class Date\n{{\n    {member}\n    public static int? parse(string text) => null;\n}}\n"
        )
    };
    let format = "public static string format(int timestamp, string pattern) => global.date(pattern, timestamp);";
    let clock = "namespace App;\n\nimport Sharp.Time.Date;\n\npublic class Clock\n{\n    public string year() => Date.format(0, \"Y\");\n}\n";
    // The test codebase has no PHP stubs, so it declares the PHP function the library calls.
    let php_date =
        "<?php\n\nfunction date(string $format, ?int $timestamp = null): string\n{\n    return $format;\n}\n";

    let mut db = make_database(vec![("src/Clock.sharp", clock), ("src/date.php", php_date)]);
    let mut file = File::new(
        Cow::Borrowed(&b"library/Sharp/Time/Date.sharp"[..]),
        FileType::Host,
        None,
        Cow::Owned(date("").into_bytes()),
    );
    file.is_standard_library = true;
    db.add(file);
    let missing = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("non-existent-method"))
            .count()
    };
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(missing(&service), 1);

    db.update(FileId::new(b"library/Sharp/Time/Date.sharp"), Cow::Owned(date(format).into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(missing(&service), 0);
    assert_matches_full(&service, &db, "added member");

    db.update(FileId::new(b"library/Sharp/Time/Date.sharp"), Cow::Owned(date("").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(missing(&service), 1);
    assert_matches_full(&service, &db, "removed member");
}

/// Spec section 29: a call into a package's `.sharp` file has the effects of the body it runs, as `mago compile`,
/// which checks each package's `.sharp` files as the project's, solves them. So `Writing.run`, which implements the
/// pure `Audit.run`, is refused for the vendored `Writer.write`, which reads the clock, though the package's file
/// reports nothing of its own. An edit of another file keeps the refusal, and analyzes neither the package's file
/// nor `Writing` again.
#[test]
fn test_a_call_into_a_vendored_sharp_body_has_its_effects() {
    let writer = "namespace Tools;\n\nimport Acme.Chrono;\n\npublic class Writer\n{\n    public int write() => Chrono.now();\n}\n";
    let clock = "namespace App.Stubs;\n\nimport Acme.Chrono;\n\nextern Chrono.now uses Clock;\n";
    let now = "<?php\nnamespace Acme\\Chrono;\nfunction now(): int { return time(); }\n";
    let audit =
        "namespace App;\n\nimport Tools.Writer;\n\npublic interface Audit\n{\n    void run(Writer writer);\n}\n";
    let writing = "namespace App;\n\nimport Tools.Writer;\n\npublic class Writing : Audit\n{\n    public void run(Writer writer) { writer.write(); }\n}\n";
    let note =
        |text: &str| format!("namespace App;\n\npublic class Note\n{{\n    public string text() => \"{text}\";\n}}\n");
    let note_id = FileId::new(b"src/Note.sharp");
    let mut db = make_database(vec![
        ("src/Audit.sharp", audit),
        ("src/Writing.sharp", writing),
        ("src/Note.sharp", note("a").as_str()),
        ("src/Clock.sharp", clock),
        ("src/Acme/Chrono/now.php", now),
    ]);
    db.add(File::new(
        Cow::Borrowed(&b"vendor/acme/tools/Tools/Writer.sharp"[..]),
        FileType::Vendored,
        None,
        Cow::Owned(writer.as_bytes().to_vec()),
    ));
    let refused = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("incompatible-effects"))
            .map(|issue| issue.message.clone())
            .collect::<Vec<_>>()
    };
    let expected = [
        "`Writing.run` reaches `Writer.write`, which calls `Chrono.now` with the effect `Clock`, so the pure `Audit.run` cannot accept it.",
    ];

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(refused(&service), expected);

    db.update(note_id, Cow::Owned(note("b").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[note_id])).expect("Incremental analysis failed.");
    assert_eq!(refused(&service), expected);
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([note_id]));
    assert_matches_full(&service, &db, "Note.text returns b");
}

/// A plain class that implements a PHP# interface keys its methods by their exact names, spec section 24, so an edit
/// of `Room::syncedId` drops the uses its old body made, and spec section 5's too-wide warning, which reads the uses
/// of every file, returns as a full run reports it, whether the edit changes the body or the signature.
#[test]
fn test_watch_an_edit_of_a_method_of_a_plain_class_with_exact_names_drops_the_uses_it_made() {
    let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";
    let synced = "namespace App.Web;\n\ninternal interface Synced\n{\n    int? syncedId();\n}\n";
    let room = |returns: &str, body: &str| {
        format!(
            "<?php\n\nnamespace App\\Web;\n\nuse App\\Shop\\Cart;\n\nfinal class Room implements Synced\n{{\n    public function __construct(private Cart $cart) {{}}\n\n    #[\\Override]\n    public function syncedId(): {returns}\n    {{\n        return {body};\n    }}\n}}\n"
        )
    };
    let room_id = FileId::new(b"src/Web/Room.php");
    // The warning runs in a project, whose files the loader marks from its composer.json.
    let mut db = make_database(vec![]);
    for (name, contents) in [
        ("src/Shop/Cart.sharp", cart.to_owned()),
        ("src/Web/Synced.sharp", synced.to_owned()),
        ("src/Web/Room.php", room("?int", "$this->cart->total()")),
    ] {
        let mut file =
            File::new(Cow::Owned(name.as_bytes().to_vec()), FileType::Host, None, Cow::Owned(contents.into_bytes()));
        file.is_project = true;
        db.add(file);
    }
    let too_wide = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
            .map(|issue| issue.message.clone())
            .collect::<Vec<_>>()
    };
    let unused = ["`Cart.total` is public, and nothing outside `Cart` uses it."];

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(too_wide(&service), Vec::<String>::new());

    for (returns, body, expected, context) in [
        ("?int", "1", &unused[..], "Room.syncedId's body stops calling Cart.total"),
        ("?int", "$this->cart->total()", &[][..], "Room.syncedId's body calls Cart.total again"),
        ("int", "1", &unused[..], "Room.syncedId's signature changes and it stops calling Cart.total"),
    ] {
        db.update(room_id, Cow::Owned(room(returns, body).into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[room_id])).expect("Incremental analysis failed.");
        assert_eq!(too_wide(&service), expected, "{context}");
        assert_matches_full(&service, &db, context);
    }
}

/// Spec section 23: a library's function in PHP's root namespace has the namespace an `extern namespace` line gives
/// it, so adding or deleting the declarations file that holds the line changes what a project file's
/// `Foundation.abort(…)` names, though neither the project file nor the helpers changed.
#[test]
fn test_watch_an_extern_namespace_line_added_or_deleted_reaches_the_callers_of_its_function() {
    let helpers = "<?php\n\nfunction abort(int $code): int\n{\n    return $code;\n}\n";
    let application = "<?php\n\nnamespace Vendor\\Foundation;\n\nclass Application\n{\n}\n";
    let page = "namespace App;\n\nimport Vendor.Foundation;\n\npublic class Page\n{\n    public int missing() => Foundation.abort(404);\n}\n";
    let externs = "namespace App;\n\nimport Vendor.Foundation;\n\nextern namespace Foundation for abort;\n\nextern Foundation.abort uses none;\n";
    let externs_id = FileId::new(b"src/Externs.sharp");
    let mut db = make_database(vec![
        ("src/Page.sharp", page),
        ("vendor/laravel/Foundation/helpers.php", helpers),
        ("vendor/laravel/Foundation/Application.php", application),
    ]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.level == mago_reporting::Level::Error)
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_ne!(errors(&service), 0, "the class beside the helpers gives abort no namespace");

    db.add(File::new(
        Cow::Borrowed(&b"src/Externs.sharp"[..]),
        FileType::Host,
        None,
        Cow::Borrowed(externs.as_bytes()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 0, "the line gives abort the namespace Vendor.Foundation");
    assert_eq!(
        service.work().analyzed_files,
        HashSet::from_iter([externs_id, FileId::new(b"src/Page.sharp")]),
        "the extern namespace line is added"
    );
    assert_matches_full(&service, &db, "the extern namespace line is added");

    db.delete(externs_id);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_ne!(errors(&service), 0, "abort loses its namespace again");
    assert_matches_full(&service, &db, "the extern namespace line is deleted");
}

/// Spec section 23: a class-like of a file's namespace wins over the default class-like of its short name, so
/// declaring `App\Math` changes what `Math` means in each file of `App` that names it, and deleting it changes it
/// back. The test database holds no standard library, so `Math` names no class without `App\Math`. Only the files
/// that name `Math` are scanned and analyzed again.
#[test]
fn test_watch_a_class_that_wins_over_a_default_class_rechecks_the_files_that_name_it() {
    let page = "namespace App;\n\npublic class Page\n{\n    public int top() => Math.max(1, 2);\n}\n";
    let other = "namespace App;\n\npublic class Other\n{\n    public int one() => 1;\n}\n";
    let math = "namespace App;\n\npublic static class Math\n{\n    public static int max(int a, int b) => a;\n}\n";
    let (page_id, math_id) = (FileId::new(b"src/Page.sharp"), FileId::new(b"src/Math.sharp"));
    let mut db = make_database(vec![("src/Page.sharp", page), ("src/Other.sharp", other)]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.level == mago_reporting::Level::Error)
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(errors(&service), 1, "`Math` names no class");

    db.add(File::new(Cow::Borrowed(&b"src/Math.sharp"[..]), FileType::Host, None, Cow::Borrowed(math.as_bytes())));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 0, "`Math` names `App.Math`");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([page_id, math_id]), "App.Math is declared");
    assert_matches_full(&service, &db, "App.Math is declared");

    db.delete(math_id);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 1, "`Math` names no class again");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([page_id]), "App.Math is deleted");
    assert_matches_full(&service, &db, "App.Math is deleted");
}

/// Spec section 23: a project holds one `[Import]` of a PHP function, so two are refused in both files, and an edit
/// that removes one drops the refusal from the other file too, as an analysis from scratch does, though that file
/// is unchanged.
#[test]
fn test_watch_an_import_namesake_removed_from_another_file_drops_the_duplicate_error() {
    let words = "namespace App;\n\nimport Sharp.Interop.Import;\n\npublic static class Words\n{\n    [Import(\"strtoupper\")]\n    public static string upper(string text);\n}\n";
    let other = |contents: &str| {
        format!(
            "namespace App;\n\nimport Sharp.Interop.Import;\n\npublic static class Other\n{{\n    [Import(\"strlen\")]\n    public static int length(string text);\n{contents}}}\n"
        )
    };
    let imported = "\n    [Import(\"strtoupper\")]\n    public static string shout(string text);\n";
    let other_id = FileId::new(b"src/Other.sharp");
    let mut db = make_database(vec![("src/Words.sharp", words), ("src/Other.sharp", &other(imported))]);
    let duplicates = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("duplicate-definition"))
            .count()
    };

    let mut service = make_library_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(duplicates(&service), 2, "both imports are refused");

    db.update(other_id, Cow::Owned(other("").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_matches_full_with(&service, &db, "the second import is removed", make_library_watch_service);
}

/// An edit keeps the class-likes that win over a default one as an analysis of the edited tree from scratch finds
/// them: the standard library's, from its codex, and a project's polyfill of a built-in class, whose name the
/// built-in keeps in the codebase.
#[test]
fn an_edit_keeps_the_namespace_classes_an_analysis_from_scratch_finds() {
    let mut library = make_library_watch_service(&make_library_database(vec![]));
    library.analyze().expect("The library's analysis failed.");
    let codex = Arc::new(library.library_codex(|issues| issues).expect("The library's codex failed."));
    let analyzed = |db: &Database<'_>| {
        let mut service = make_library_watch_service(db).with_library(Some(Arc::clone(&codex)));
        service.analyze().expect("Full analysis failed.");

        service
    };
    let page = "namespace App;\n\npublic class Page\n{\n    public int top() => 1;\n}\n";
    let polyfill = "<?php\n\nif (!class_exists('ValueError')) {\n    class ValueError extends Error {}\n}\n";
    let mut db = make_database(vec![("src/Page.sharp", page), ("src/polyfill.php", polyfill)]);
    let mut service = analyzed(&db);

    db.update(FileId::new(b"src/Page.sharp"), Cow::Owned(page.replace("=> 1", "=> 2").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");

    let (only_incremental, only_clean) = diff_issues(
        &service.last_issues().expect("the service holds an analysis"),
        &analyzed(&db).last_issues().expect("the clean analysis holds issues"),
    );
    assert_eq!((only_incremental, only_clean), (Vec::<String>::new(), Vec::<String>::new()));
}

/// An extension member changes what a call of a member of its name means in any file, so adding or deleting one
/// rechecks the files that call a member of that name, and no other.
#[test]
fn test_watch_an_extension_member_added_or_deleted_rechecks_the_files_that_call_its_name() {
    let boxed = "namespace App;\n\npublic class Box\n{\n    public int size() => 1;\n}\n";
    let usage = "namespace App;\n\npublic class Use\n{\n    public int run(Box box) => box.doubled();\n}\n";
    let other = "namespace App;\n\npublic class Other\n{\n    public int one() => 1;\n}\n";
    let without = "namespace App;\n\npublic static class Extras\n{\n    public static int one() => 1;\n}\n";
    let with = "namespace App;\n\npublic static class Extras\n{\n    public static int one() => 1;\n\n    extension(Box box)\n    {\n        public int doubled() => box.size() * 2;\n    }\n}\n";
    let (extras_id, use_id) = (FileId::new(b"src/Extras.sharp"), FileId::new(b"src/Use.sharp"));
    let mut db = make_database(vec![
        ("src/Box.sharp", boxed),
        ("src/Use.sharp", usage),
        ("src/Other.sharp", other),
        ("src/Extras.sharp", without),
    ]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.level == mago_reporting::Level::Error)
            .count()
    };
    let edit = |db: &mut Database<'_>, contents: &'static str| {
        db.update(extras_id, Cow::Borrowed(contents.as_bytes()));
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(errors(&service), 1, "Box has no member doubled");

    edit(&mut db, with);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 0, "the extension gives Box doubled");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([extras_id, use_id]), "the extension is added");
    assert_matches_full(&service, &db, "the extension is added");

    edit(&mut db, without);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 1, "Box has no member doubled again");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([extras_id, use_id]), "the extension is deleted");
    assert_matches_full(&service, &db, "the extension is deleted");
}

/// Spec section 11: a bound that names a type no file declares is the refused type only while the type is missing.
/// Declaring it in another file gives the unchanged file's bound back, clears the type parameters it marked as
/// named by a refused bound, and checks the type arguments against the bound again, and a write of the bound's
/// get-only property against its accessors.
#[test]
fn test_watch_a_bound_whose_missing_type_is_declared_later_bounds_again() {
    let bounded = "namespace App;\n\npublic static class Bounded\n{\n    public static T held<T : Holder<TOther>, TOther>(T value, TOther other) => value;\n\n    public static int written() => Bounded.held<int, int>(1, 2);\n\n    public static void touch<TBox : Holder<int>>(readonly TBox box)\n    {\n        box.size = 1;\n    }\n}\n";
    let holder = "namespace App;\n\npublic interface Holder<TItem>\n{\n    int size { get; }\n}\n";
    let mut db = make_database(vec![
        ("src/Bounded.sharp", bounded),
        ("src/Other.sharp", "namespace App;\n\npublic class Other\n{\n}\n"),
    ]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.level == mago_reporting::Level::Error)
            .map(|issue| issue.message.clone())
            .collect::<Vec<_>>()
    };
    let bounds = |service: &IncrementalAnalysisService| {
        let held =
            service.codebase().get_method(word(b"App\\Bounded"), word("held")).expect("Bounded.held is declared");
        let template = |name: &str| &held.template_types[&mago_word::word(name)];

        (
            template("T")
                .constraint
                .types
                .iter()
                .all(|atomic| matches!(atomic, mago_codex::ttype::atomic::TAtomic::Error)),
            template("TOther").named_by_refused_bound,
        )
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(errors(&service), ["Cannot find type `App.Holder`.", "Cannot find type `App.Holder`."]);
    assert_eq!(bounds(&service), (true, true), "the bound names a missing type");

    db.add(File::new(Cow::Borrowed(&b"src/Holder.sharp"[..]), FileType::Host, None, Cow::Borrowed(holder.as_bytes())));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(
        errors(&service),
        ["Type argument `int` does not satisfy `Bounded.held<T, TOther>`'s `T`.", "`size` of `Holder` is get-only."]
    );
    assert_eq!(bounds(&service), (false, false), "the bound is Holder<TOther> again");
    assert_eq!(
        service.work().analyzed_files,
        HashSet::from_iter([FileId::new(b"src/Holder.sharp"), FileId::new(b"src/Bounded.sharp")])
    );
    assert_matches_full(&service, &db, "Holder is declared");
}

/// A file that names a class before it exists is analyzed again once the class is declared: the class's file failed
/// to parse and is fixed, or the file was added, and the file that names it reads a class that is there.
#[test]
fn a_class_declared_after_a_file_names_it_is_found_on_the_next_compile() {
    let probe = "namespace App.Probe;\n\nimport App.Fresh.Widget;\n\ninternal final class Probe\n{\n    internal int read() => new Widget(1).size;\n}\n";
    let broken = "namespace App.Fresh;\n\npublic struct Widget(public int size { get; });\n";
    let widget =
        "namespace App.Fresh;\n\npublic final class Widget\n{\n    public Widget(public int size { get; }) {}\n}\n";
    let missing = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("non-existent-class-like"))
            .count()
    };

    for (first, context) in [(Some(broken), "Widget is fixed"), (None, "Widget is added")] {
        let mut db = make_database(vec![("src/App/Probe.sharp", probe)]);
        if let Some(first) = first {
            db.add(File::new(
                Cow::Borrowed(&b"src/App/Widget.sharp"[..]),
                FileType::Host,
                None,
                Cow::Borrowed(first.as_bytes()),
            ));
        }
        let mut service = make_watch_service(&db);
        service.analyze().expect("Initial analysis failed.");
        assert_eq!(missing(&service), 1, "{context}: Probe names a class no file declares");

        if first.is_some() {
            db.update(FileId::new(b"src/App/Widget.sharp"), Cow::Owned(widget.as_bytes().to_vec()));
        } else {
            db.add(File::new(
                Cow::Borrowed(&b"src/App/Widget.sharp"[..]),
                FileType::Host,
                None,
                Cow::Borrowed(widget.as_bytes()),
            ));
        }
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental analysis failed.");

        assert_eq!(missing(&service), 0, "{context}: Probe names a class a file declares");
        assert!(service.work().analyzed_files.contains(&FileId::new(b"src/App/Probe.sharp")), "{context}");
        assert_matches_full(&service, &db, context);
    }
}

/// Only a bound population refused for a missing type scans its file again once a file declares that type, so an
/// edit of a class-like that an accepted bound names rechecks what its signature reaches alone.
#[test]
fn test_watch_an_edit_of_a_type_an_accepted_bound_names_stays_incremental() {
    let bounded = "namespace App;\n\npublic static class Bounded\n{\n    public static T held<T : Holder<int>>(T value) => value;\n}\n";
    let holder =
        |size: &str| format!("namespace App;\n\npublic interface Holder<TItem>\n{{\n    int size() => {size};\n}}\n");
    let holder_id = FileId::new(b"src/Holder.sharp");
    let mut db = make_database(vec![("src/Bounded.sharp", bounded), ("src/Holder.sharp", &holder("1"))]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(holder_id, Cow::Owned(holder("2").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[holder_id])).expect("Incremental analysis failed.");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([holder_id]), "only Holder's file is analyzed again");
    assert_matches_full(&service, &db, "Holder.size returns 2");

    // A bound the checker refuses stays refused once the type it names exists, so declaring that type stays
    // incremental: the file that names nothing of it is not analyzed again.
    let unioned = "namespace App;\n\npublic static class Unioned\n{\n    public static T held<T : Shelf|int>(T value) => value;\n}\n";
    let shelf = "namespace App;\n\npublic interface Shelf\n{\n}\n";
    let bounded_id = FileId::new(b"src/Bounded.sharp");
    let shelf_id = FileId::new(b"src/Shelf.sharp");
    let mut db = make_database(vec![("src/Unioned.sharp", unioned), ("src/Bounded.sharp", bounded)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.add(File::new(Cow::Borrowed(&b"src/Shelf.sharp"[..]), FileType::Host, None, Cow::Borrowed(shelf.as_bytes())));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert!(service.work().analyzed_files.contains(&shelf_id), "{:?}", service.work().analyzed_files);
    assert!(!service.work().analyzed_files.contains(&bounded_id), "{:?}", service.work().analyzed_files);
    assert_matches_full(&service, &db, "Shelf is declared");
}

/// Spec section 11: the trait that holds a generic interface's default bodies takes the interface's type parameters,
/// with their bounds as written, so a bound that names a missing type is refused in the trait too.
#[test]
fn test_a_default_bodies_trait_keeps_its_interfaces_refused_bound() {
    let shelved = "namespace App;\n\npublic interface Shelved<T : Holder<int>>\n{\n    int kind(T item) => 1;\n}\n";
    let db = make_database(vec![("src/Shelved.sharp", shelved)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    let defaults = service
        .codebase()
        .get_class_like(mago_codex::defaults_trait_name(b"App\\Shelved"))
        .expect("Shelved's default bodies are a trait");
    let bound = &defaults.template_types[&mago_word::word("T")];
    assert!(bound.constraint.types.iter().all(|atomic| matches!(atomic, mago_codex::ttype::atomic::TAtomic::Error)));
}

/// Spec section 23: a root function an `extern namespace` line names takes the line's namespace once a file declares
/// it, so a project file's `Foundation.abort(…)`, refused while no `abort` existed, compiles once the helpers file
/// declares it, and is refused again once an edit of the helpers drops it, though the project file never changed.
#[test]
fn test_watch_a_root_function_an_extern_namespace_line_names_added_or_dropped_reaches_its_callers() {
    let application = "<?php\n\nnamespace Vendor\\Foundation;\n\nclass Application\n{\n}\n";
    let helpers = "<?php\n\nfunction abort(int $code): int\n{\n    return $code;\n}\n";
    let other = "<?php\n\nfunction report(int $code): int\n{\n    return $code;\n}\n";
    let page = "namespace App;\n\nimport Vendor.Foundation;\n\npublic class Page\n{\n    public int missing() => Foundation.abort(404);\n}\n";
    let externs = "namespace App;\n\nimport Vendor.Foundation;\n\nextern namespace Foundation for abort;\n\nextern Foundation.abort uses none;\n";
    let helpers_id = FileId::new(b"vendor/laravel/Foundation/helpers.php");
    let mut db = make_database(vec![
        ("src/Page.sharp", page),
        ("src/Externs.sharp", externs),
        ("vendor/laravel/Foundation/Application.php", application),
    ]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.level == mago_reporting::Level::Error)
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_ne!(errors(&service), 0, "no file declares abort");

    db.add(File::new(
        Cow::Borrowed(&b"vendor/laravel/Foundation/helpers.php"[..]),
        FileType::Host,
        None,
        Cow::Borrowed(helpers.as_bytes()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_eq!(errors(&service), 0, "the helpers declare the abort the line names");
    assert_matches_full(&service, &db, "the helpers are added");

    db.update(helpers_id, Cow::Borrowed(other.as_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");
    assert_ne!(errors(&service), 0, "the helpers no longer declare abort");
    assert_matches_full(&service, &db, "abort is dropped from the helpers");
}

/// Parent changes return type making child's override incompatible.
#[test]
fn test_watch_parent_return_type_change_child_untouched() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent changes return type to int — child's override is now incompatible.
    let base_v2 = "<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent return type changed");

    // Revert parent — child should be compatible again.
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent reverted");
}

#[test]
fn an_unchanged_caller_of_a_method_whose_return_type_changed_is_analyzed_again() {
    let label_v1 = "<?php\nclass Label {\n    public static function name(): string { return 'x'; }\n}\n";
    let caller = "<?php\nclass Caller {\n    public static function echo(): string { return Label::name(); }\n}\n";

    let mut db = make_database(vec![("src/Label.php", label_v1), ("src/Caller.php", caller)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    let label_v2 = "<?php\nclass Label {\n    public static function name(): int { return 1; }\n}\n";
    db.update(FileId::new(b"src/Label.php"), Cow::Owned(label_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "return type changed");
}

#[test]
fn an_unchanged_caller_through_a_child_class_of_a_parent_method_whose_return_type_changed_is_analyzed_again() {
    let base_v1 = "<?php\nclass Base {\n    public function label(): string { return 'p'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n}\n";
    let caller =
        "<?php\nclass Caller {\n    public static function echo(): string { return (new Child())->label(); }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child), ("src/Caller.php", caller)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    let base_v2 = "<?php\nclass Base {\n    public function label(): int { return 1; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent return type changed");
}

/// Parent changes parameter type making child's override incompatible.
#[test]
fn test_watch_parent_param_type_change_child_untouched() {
    let base_v1 = "<?php\nclass Base {\n    public function process(int $x): void { echo $x; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function process(int $x): void { echo $x + 1; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent changes parameter type to string.
    let base_v2 = "<?php\nclass Base {\n    public function process(string $x): void { echo $x; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent param type changed");
}

/// Parent adds a new method — child's existing override should still work.
#[test]
fn test_watch_parent_adds_method_child_untouched() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent adds a new method.
    let base_v2 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n    public function extra(): void {}\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent added method");
}

#[test]
fn a_method_added_to_a_parent_reaches_each_subclass_and_each_signature_naming_it_as_a_clean_compile_does() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n}\n";
    let grandchild = "<?php\nclass Grandchild extends Child {\n}\n";
    let caller = "<?php\nclass Caller {\n    public static function go(): void { (new Grandchild())->extra(); }\n}\n";
    let taker = "<?php\nfunction take(Base $base): string { return $base->run(); }\n";
    let holder = "<?php\nclass Holder {\n    public Base $item;\n    public function __construct(Base $item) { $this->item = $item; }\n}\n";
    let wrapper = "<?php\nclass Wrapper {\n    public function make(Holder $holder): Holder { $holder->item->run(); return $holder; }\n}\n";

    let mut db = make_database(vec![
        ("src/Base.php", base_v1),
        ("src/Child.php", child),
        ("src/Grandchild.php", grandchild),
        ("src/Caller.php", caller),
        ("src/take.php", taker),
        ("src/Holder.php", holder),
        ("src/Wrapper.php", wrapper),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    let base_v2 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n    public function extra(): void {}\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "method added to the parent");

    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "method removed from the parent");
}

/// Parent removes the method that child overrides.
#[test]
fn test_watch_parent_removes_overridden_method() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n    public function other(): void {}\n}\n";
    let child =
        "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent removes the overridden method — child's #[Override] now has no parent method.
    let base_v2 = "<?php\nclass Base {\n    public function other(): void {}\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent removed overridden method");
}

/// Child changes return type to become incompatible with parent.
#[test]
fn test_watch_child_return_type_becomes_incompatible() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - compatible");

    // Child changes return type to float — now incompatible.
    let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child return type incompatible");

    // Child fixes return type — compatible again.
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child return type fixed");
}

/// Child adds #[Override] attribute — signature change.
#[test]
fn test_watch_child_adds_override_attribute() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - no Override");

    // Add #[Override].
    let child_v2 = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child added Override");
}

/// Child removes #[Override] attribute — signature change, should report missing-override.
#[test]
fn test_watch_child_removes_override_attribute() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 =
        "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - with Override");

    // Remove #[Override].
    let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child removed Override");
}

/// Body-only change in child class with diff=true.
#[test]
fn test_watch_body_change_in_child() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body-only change in child.
    let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): float { echo 'hi'; return 1.0; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change in child");
}

/// Body-only change in parent class with diff=true.
#[test]
fn test_watch_body_change_in_parent() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body-only change in parent.
    let base_v2 = "<?php\nclass Base {\n    public function run(): string { return 'changed'; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change in parent");
}

/// Body-only change in unrelated file with diff=true.
#[test]
fn test_watch_body_change_in_unrelated_file() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";
    let unrelated_v1 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hello'; }\n}\n";

    let mut db =
        make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body-only change in unrelated file.
    let unrelated_v2 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hi'; }\n}\n";
    db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change in unrelated file");
}

/// After a body-only change in an unrelated file with diff=true, an editor's analysis of the unchanged `Child`
/// reports what it reports after a full analysis, though the warm run skipped `Child`'s class.
#[test]
fn test_watch_one_file_analysis_after_a_body_change_in_an_unrelated_file() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";
    let unrelated_v1 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hello'; }\n}\n";
    let unrelated_v2 = "<?php\nclass Unrelated {\n    public function greet(): string { return 'hi'; }\n}\n";
    let child_file = FileId::new(b"src/Child.php");

    let mut db =
        make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/Unrelated.php", unrelated_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    db.update(FileId::new(b"src/Unrelated.php"), Cow::Owned(unrelated_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    let mut fresh = make_watch_service(&db);
    fresh.analyze().expect("Full analysis failed.");

    let full = fresh.analyze_file(child_file);
    assert!(!full.is_empty(), "Child's return type and unused method are reported");
    let (only_warm, only_full) = diff_issues(&service.analyze_file(child_file), &full);
    assert!(
        only_warm.is_empty() && only_full.is_empty(),
        "Only after the warm run: {only_warm:?}\n  Only after the full analysis: {only_full:?}"
    );
}

/// Add a method to one class in a multi-class file — other class's issues preserved.
#[test]
fn test_watch_add_method_multi_class_file() {
    let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
    let child_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add a method to Helper — signature change for Helper, Child untouched.
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "    public function extra(): void { echo []; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "added method to Helper");

    // Revert — should restore original issues exactly.
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "reverted Helper method addition");
}

/// Remove a method from a class.
#[test]
fn test_watch_remove_method_from_class() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function run(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "    private function alsoUnused(): void {}\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Remove alsoUnused method.
    let child_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function run(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "removed method");
}

/// Add a new private unused method.
#[test]
fn test_watch_add_unused_private_method() {
    let code_v1 = "<?php\nclass Foo {\n    public function bar(): void { echo 'bar'; }\n}\n";

    let mut db = make_database(vec![("src/Foo.php", code_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add an unused private method.
    let code_v2 = "<?php\nclass Foo {\n    public function bar(): void { echo 'bar'; }\n    private function secret(): void {}\n}\n";
    db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "added unused private method");
}

/// A private method was called; caller is removed → method becomes unused.
#[test]
fn test_watch_method_becomes_unused_after_caller_removed() {
    let code_v1 = concat!(
        "<?php\n",
        "class Foo {\n",
        "    public function bar(): void { $this->helper(); }\n",
        "    private function helper(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Foo.php", code_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - helper is used");

    // Remove the call to helper — it becomes unused.
    let code_v2 = concat!(
        "<?php\n",
        "class Foo {\n",
        "    public function bar(): void { echo 'no helper'; }\n",
        "    private function helper(): void { echo 'help'; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "helper became unused");
}

/// A private method was unused; caller is added → method is now used.
#[test]
fn test_watch_method_becomes_used_after_caller_added() {
    let code_v1 = concat!(
        "<?php\n",
        "class Foo {\n",
        "    public function bar(): void { echo 'no helper'; }\n",
        "    private function helper(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Foo.php", code_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - helper is unused");

    // Add a call to helper — it becomes used.
    let code_v2 = concat!(
        "<?php\n",
        "class Foo {\n",
        "    public function bar(): void { $this->helper(); }\n",
        "    private function helper(): void { echo 'help'; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Foo.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "helper became used");
}

/// An array callable names a method its class does not have yet; the class adds it.
#[test]
fn test_watch_array_callable_method_added_later() {
    let foo_v1 = "<?php\nfinal class Foo {}\n";
    let caller =
        "<?php\n/** @return list<string> */\nfunction callable_pair(): array { return [Foo::class, 'bar']; }\n";

    let mut db = make_database(vec![("src/Foo.php", foo_v1), ("src/caller.php", caller)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - Foo has no bar");

    let foo_v2 = "<?php\nfinal class Foo {\n    public static function bar(): void {}\n}\n";
    db.update(FileId::new(b"src/Foo.php"), Cow::Owned(foo_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "Foo added bar");

    let mut fresh = make_watch_service(&db);
    fresh.analyze().expect("Full analysis failed.");
    let bar = (word(b"foo"), word(b"bar"));
    assert_eq!(
        service.symbol_references().count_referencing_symbols(&bar, false),
        fresh.symbol_references().count_referencing_symbols(&bar, false),
        "incremental references to Foo::bar != full"
    );
}

/// Cross-file reference: function called from another file, that file removes the call.
#[test]
fn test_watch_cross_file_reference_removed() {
    let lib = "<?php\nfunction helper(): int { return 42; }\n";
    let caller_v1 = "<?php\nfunction main_fn(): int { return helper(); }\n";

    let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Caller stops calling helper.
    let caller_v2 = "<?php\nfunction main_fn(): int { return 99; }\n";
    db.update(FileId::new(b"src/caller.php"), Cow::Owned(caller_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "cross-file reference removed");
}

/// Cross-file reference: function was not called, another file adds a call.
#[test]
fn test_watch_cross_file_reference_added() {
    let lib = "<?php\nfunction helper(): int { return 42; }\n";
    let caller_v1 = "<?php\nfunction main_fn(): int { return 99; }\n";

    let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - no call");

    // Caller adds a call to helper.
    let caller_v2 = "<?php\nfunction main_fn(): int { return helper(); }\n";
    db.update(FileId::new(b"src/caller.php"), Cow::Owned(caller_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "cross-file reference added");
}

/// Parent class deleted — child's extends is now dangling.
#[test]
fn test_watch_parent_class_deleted() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Delete parent class file.
    db.delete(FileId::new(b"src/Base.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent deleted");
}

/// Child class deleted — parent should be unaffected.
#[test]
fn test_watch_child_class_deleted() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Delete child class file.
    db.delete(FileId::new(b"src/Child.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child deleted");
}

/// Parent class re-added after deletion.
#[test]
fn test_watch_parent_class_deleted_then_readded() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Delete parent.
    db.delete(FileId::new(b"src/Base.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent deleted");

    // Re-add parent.
    db.add(File::new(Cow::Owned(b"src/Base.php".to_vec()), FileType::Host, None, Cow::Owned(base.as_bytes().to_vec())));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent re-added");
}

/// File has two classes; change signature of one, other's issues preserved.
#[test]
fn test_watch_multi_class_file_one_class_signature_change() {
    let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
    let file_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class AnotherClass {\n",
        "    public function doStuff(): void { echo 'stuff'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change AnotherClass signature — Child issues must be preserved.
    let file_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class AnotherClass {\n",
        "    public function doStuff(): void { echo 'stuff'; }\n",
        "    public function newMethod(): void { echo []; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "one class changed in multi-class file");
}

/// File has two classes; change signature of one, then revert.
#[test]
fn test_watch_multi_class_file_change_and_revert() {
    let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
    let file_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change Helper.
    let file_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "    public function extra(): int { return 1; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "changed Helper");

    // Revert.
    db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "reverted multi-class file");
}

/// File has two classes; body-only change in one, other's issues preserved.
#[test]
fn test_watch_multi_class_file_body_only_change() {
    let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
    let file_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body-only change in Helper.
    let file_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'changed'; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body-only change in multi-class file");
}

/// A new child class is added in a new file extending an existing parent.
#[test]
fn test_watch_new_child_class_added() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - no child");

    // Add a new child class file with incompatible return type.
    let child = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n";
    db.add(File::new(
        Cow::Owned(b"src/Child.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(child.as_bytes().to_vec()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "new child class added");
}

/// An interface is implemented; then the implementation is removed.
#[test]
fn test_watch_interface_implementation_added_and_removed() {
    let iface = "<?php\ninterface Printable {\n    public function print(): string;\n}\n";
    let class_v1 = "<?php\nclass Printer {\n    public function print(): string { return 'hello'; }\n}\n";

    let mut db = make_database(vec![("src/Printable.php", iface), ("src/Printer.php", class_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - no implementation");

    // Add implements clause.
    let class_v2 =
        "<?php\nclass Printer implements Printable {\n    public function print(): string { return 'hello'; }\n}\n";
    db.update(FileId::new(b"src/Printer.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "added implements");

    // Remove implements clause.
    db.update(FileId::new(b"src/Printer.php"), Cow::Owned(class_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "removed implements");
}

/// Multiple sequential signature changes across different files.
#[test]
fn test_watch_sequential_changes_across_files() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";
    let user_code = "<?php\nfunction useChild(): string { return (new Child())->run(); }\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child), ("src/user.php", user_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Cycle 1: Change base return type.
    db.update(
        FileId::new(b"src/Base.php"),
        Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "cycle 1: base changed");

    // Cycle 2: Change child return type to match new base.
    db.update(
        FileId::new(b"src/Child.php"),
        Cow::Owned(b"<?php\nclass Child extends Base {\n    public function run(): int { return 99; }\n    private function unused(): void {}\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "cycle 2: child matched base");

    // Cycle 3: Change user code.
    db.update(
        FileId::new(b"src/user.php"),
        Cow::Owned(b"<?php\nfunction useChild(): int { return (new Child())->run() + 1; }\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "cycle 3: user code changed");
}

/// An edit that removes a class from a file, with its parent unchanged, gives the issues a clean pass of the edited
/// tree gives.
#[test]
fn test_watch_a_class_removed_from_a_file_leaves_no_inherits_edge() {
    let base = "<?php\nclass Base {}\n";
    let child = "<?php\nclass Child extends Base {}\nclass Other {}\n";
    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");

    db.update(FileId::new(b"src/Child.php"), Cow::Owned(b"<?php\nclass Other {}\n".to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");

    assert_matches_full(&service, &db, "the class was removed");
}

/// Alternating body and signature changes in the same file.
#[test]
fn test_watch_alternating_body_and_signature_changes() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body change.
    let child_body = "<?php\nclass Child extends Base {\n    public function run(): float { echo 'x'; return 1.0; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_body.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change");

    // Signature change.
    let child_sig = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): float { echo 'x'; return 1.0; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_sig.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "signature change");

    // Another body change.
    let child_body2 = "<?php\nclass Child extends Base {\n    #[\\Override] public function run(): float { echo 'y'; return 2.0; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_body2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "another body change");

    // Revert to original.
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "reverted to original");
}

/// Three-level inheritance chain: grandparent, parent, child.
#[test]
fn test_watch_three_level_inheritance() {
    let grandparent = "<?php\nclass GrandParent_ {\n    public function run(): string { return 'gp'; }\n}\n";
    let parent =
        "<?php\nclass Parent_ extends GrandParent_ {\n    public function run(): string { return 'parent'; }\n}\n";
    let child = "<?php\nclass Child extends Parent_ {\n    public function run(): string { return 'child'; }\n}\n";

    let mut db =
        make_database(vec![("src/GrandParent.php", grandparent), ("src/Parent.php", parent), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change grandparent return type — should cascade to parent and child.
    db.update(
        FileId::new(b"src/GrandParent.php"),
        Cow::Owned(b"<?php\nclass GrandParent_ {\n    public function run(): int { return 42; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "grandparent changed");

    // Fix parent to match.
    db.update(
        FileId::new(b"src/Parent.php"),
        Cow::Owned(
            b"<?php\nclass Parent_ extends GrandParent_ {\n    public function run(): int { return 1; }\n}\n".to_vec(),
        ),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent fixed");

    // Fix child to match.
    db.update(
        FileId::new(b"src/Child.php"),
        Cow::Owned(b"<?php\nclass Child extends Parent_ {\n    public function run(): int { return 2; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child fixed");
}

/// Delete and re-add a file with different content.
#[test]
fn test_watch_delete_and_readd_different_content() {
    let a = "<?php\nfunction helper(): int { return 42; }\n";
    let b = "<?php\nfunction caller(): int { return helper(); }\n";

    let mut db = make_database(vec![("src/a.php", a), ("src/b.php", b)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Delete a.php.
    db.delete(FileId::new(b"src/a.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "a.php deleted");

    // Re-add a.php with different content.
    db.add(File::new(
        Cow::Owned(b"src/a.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(b"<?php\nfunction helper(): string { return 'oops'; }\n".to_vec()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "a.php re-added with different content");
}

/// File with only a class (no standalone functions) — body change.
#[test]
fn test_watch_class_only_file_body_change() {
    let code_v1 = concat!(
        "<?php\n",
        "class Service {\n",
        "    public function handle(): void { echo 'v1'; }\n",
        "    private function log(): void { echo 'log'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Service.php", code_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body change that doesn't affect signature.
    let code_v2 = concat!(
        "<?php\n",
        "class Service {\n",
        "    public function handle(): void { echo 'v2'; $this->log(); }\n",
        "    private function log(): void { echo 'log'; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Service.php"), Cow::Owned(code_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change — log now used");

    // Remove the call again — log becomes unused.
    db.update(FileId::new(b"src/Service.php"), Cow::Owned(code_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "reverted — log unused again");
}

/// Multiple inheritance hierarchies in different files; change in one hierarchy
/// must not affect the other.
#[test]
fn test_watch_independent_hierarchies() {
    let animal_base = "<?php\nclass Animal {\n    public function speak(): string { return 'generic'; }\n}\n";
    let dog = "<?php\nclass Dog extends Animal {\n    public function speak(): string { return 'woof'; }\n}\n";
    let vehicle_base = "<?php\nclass Vehicle {\n    public function speed(): int { return 0; }\n}\n";
    let car = "<?php\nclass Car extends Vehicle {\n    public function speed(): float { return 60.0; }\n}\n";

    let mut db = make_database(vec![
        ("src/Animal.php", animal_base),
        ("src/Dog.php", dog),
        ("src/Vehicle.php", vehicle_base),
        ("src/Car.php", car),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change Animal hierarchy — Vehicle hierarchy must be unaffected.
    db.update(
        FileId::new(b"src/Animal.php"),
        Cow::Owned(b"<?php\nclass Animal {\n    public function speak(): int { return 42; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "animal hierarchy changed");

    // Change Vehicle hierarchy — Animal hierarchy must be unaffected.
    db.update(
        FileId::new(b"src/Vehicle.php"),
        Cow::Owned(b"<?php\nclass Vehicle {\n    public function speed(): string { return 'fast'; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "vehicle hierarchy changed");
}

/// Rapid edits to a file with multiple classes — stress test.
#[test]
fn test_watch_rapid_edits_multi_class_stress() {
    let base = "<?php\nclass Base {\n    public function process(): string { return 'ok'; }\n}\n";
    let file_original = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function process(): float { return 1.0; }\n",
        "    private function unused(): void {}\n",
        "}\n",
        "\n",
        "class Helper {\n",
        "    public function help(): void { echo 'help'; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/Classes.php", file_original)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    let edits = [
        // Body change in Helper.
        concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "}\n",
        ),
        // Signature change in Helper (add method).
        concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "    public function extra(): int { return 1; }\n",
            "}\n",
        ),
        // Signature change in Child (add Override).
        concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    #[\\Override] public function process(): float { return 1.0; }\n",
            "    private function unused(): void {}\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "    public function extra(): int { return 1; }\n",
            "}\n",
        ),
        // Remove unused method from Child.
        concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    #[\\Override] public function process(): float { return 1.0; }\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "    public function extra(): int { return 1; }\n",
            "}\n",
        ),
        // Remove extra from Helper.
        concat!(
            "<?php\n",
            "class Child extends Base {\n",
            "    #[\\Override] public function process(): float { return 1.0; }\n",
            "}\n",
            "\n",
            "class Helper {\n",
            "    public function help(): void { echo 'changed'; }\n",
            "}\n",
        ),
    ];

    for (i, edit) in edits.iter().enumerate() {
        db.update(FileId::new(b"src/Classes.php"), Cow::Owned(edit.as_bytes().to_vec()));
        service.update_database(db.read_only());
        service.analyze_incremental(None).expect("Incremental failed.");
        assert_matches_full(&service, &db, &format!("rapid edit {}", i + 1));
    }

    // Revert to original.
    db.update(FileId::new(b"src/Classes.php"), Cow::Owned(file_original.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "reverted to original");
}

/// Trait usage: class uses a trait, trait method changes.
#[test]
fn test_watch_trait_method_change() {
    let trait_v1 = "<?php\ntrait Greeter {\n    public function greet(): string { return 'hello'; }\n}\n";
    let class_code =
        "<?php\nclass MyClass {\n    use Greeter;\n    public function run(): string { return $this->greet(); }\n}\n";

    let mut db = make_database(vec![("src/Greeter.php", trait_v1), ("src/MyClass.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change trait method return type.
    let trait_v2 = "<?php\ntrait Greeter {\n    public function greet(): int { return 42; }\n}\n";
    db.update(FileId::new(b"src/Greeter.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "trait method return type changed");
}

/// Abstract class with concrete child — abstract method signature changes.
#[test]
fn test_watch_abstract_method_signature_change() {
    let abstract_v1 = "<?php\nabstract class Shape {\n    abstract public function area(): float;\n}\n";
    let concrete = "<?php\nclass Circle extends Shape {\n    public function area(): float { return 3.14; }\n}\n";

    let mut db = make_database(vec![("src/Shape.php", abstract_v1), ("src/Circle.php", concrete)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change abstract method return type to int — Circle's implementation is now incompatible.
    let abstract_v2 = "<?php\nabstract class Shape {\n    abstract public function area(): int;\n}\n";
    db.update(FileId::new(b"src/Shape.php"), Cow::Owned(abstract_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "abstract method return type changed");

    // Revert abstract method.
    db.update(FileId::new(b"src/Shape.php"), Cow::Owned(abstract_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "abstract method reverted");
}

/// Enum with methods — method signature change in enum.
#[test]
fn test_watch_enum_method_change() {
    let enum_v1 = concat!(
        "<?php\n",
        "enum Color: string {\n",
        "    case Red = 'red';\n",
        "    case Blue = 'blue';\n",
        "    public function label(): string { return $this->value; }\n",
        "}\n",
    );
    let user_code = "<?php\nfunction getLabel(): string { return Color::Red->label(); }\n";

    let mut db = make_database(vec![("src/Color.php", enum_v1), ("src/user.php", user_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add a new case to enum.
    let enum_v2 = concat!(
        "<?php\n",
        "enum Color: string {\n",
        "    case Red = 'red';\n",
        "    case Blue = 'blue';\n",
        "    case Green = 'green';\n",
        "    public function label(): string { return $this->value; }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Color.php"), Cow::Owned(enum_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "enum case added");
}

/// Simultaneous changes to parent and child in the same cycle.
#[test]
fn test_watch_parent_and_child_change_simultaneously() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_v1 = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Both change at the same time.
    let base_v2 = "<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n";
    let child_v2 = "<?php\nclass Child extends Base {\n    public function run(): int { return 99; }\n    private function unused(): void {}\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "both parent and child changed");
}

/// Move a class from one file to another (delete from old, add to new).
#[test]
fn test_watch_move_class_between_files() {
    let file_a_v1 = concat!(
        "<?php\n",
        "class Foo {\n",
        "    public function bar(): string { return 'foo'; }\n",
        "}\n",
        "class Helper {\n",
        "    public function help(): void { echo (new Foo())->bar(); }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/a.php", file_a_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - both in a.php");

    // Move Foo to b.php.
    let file_a_v2 = "<?php\nclass Helper {\n    public function help(): void { echo (new Foo())->bar(); }\n}\n";
    let file_b = "<?php\nclass Foo {\n    public function bar(): string { return 'foo'; }\n}\n";
    db.update(FileId::new(b"src/a.php"), Cow::Owned(file_a_v2.as_bytes().to_vec()));
    db.add(File::new(Cow::Owned(b"src/b.php".to_vec()), FileType::Host, None, Cow::Owned(file_b.as_bytes().to_vec())));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "Foo moved to b.php");
}

/// Change a class from non-abstract to abstract.
#[test]
fn test_watch_class_becomes_abstract() {
    let class_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let user = "<?php\nfunction make(): Base { return new Base(); }\n";

    let mut db = make_database(vec![("src/Base.php", class_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - concrete class");

    // Make it abstract.
    let class_v2 = "<?php\nabstract class Base {\n    abstract public function run(): string;\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "class became abstract");
}

/// Property type changes in parent, child inherits.
#[test]
fn test_watch_property_type_change_in_parent() {
    let base_v1 = "<?php\nclass Base {\n    public string $name = 'default';\n    public function getName(): string { return $this->name; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function greet(): string { return 'Hello ' . $this->name; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change property type.
    let base_v2 = "<?php\nclass Base {\n    public int $name = 42;\n    public function getName(): int { return $this->name; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent property type changed");
}

/// Multiple files with issues; edit one, all others' issues must survive.
#[test]
fn test_watch_many_files_with_issues_edit_one() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child1 = "<?php\nclass Child1 extends Base {\n    public function run(): float { return 1.0; }\n}\n";
    let child2 = "<?php\nclass Child2 extends Base {\n    public function run(): int { return 42; }\n}\n";
    let child3 = "<?php\nclass Child3 extends Base {\n    public function run(): bool { return true; }\n}\n";

    let mut db = make_database(vec![
        ("src/Base.php", base),
        ("src/Child1.php", child1),
        ("src/Child2.php", child2),
        ("src/Child3.php", child3),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Edit only Child1 (body change) — Child2 and Child3 issues must persist.
    db.update(
        FileId::new(b"src/Child1.php"),
        Cow::Owned(
            b"<?php\nclass Child1 extends Base {\n    public function run(): float { echo 'x'; return 1.0; }\n}\n"
                .to_vec(),
        ),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "edit Child1 body");

    // Edit only Child2 (signature change) — Child1 and Child3 issues must persist.
    db.update(
        FileId::new(b"src/Child2.php"),
        Cow::Owned(
            b"<?php\nclass Child2 extends Base {\n    #[\\Override] public function run(): int { return 42; }\n}\n"
                .to_vec(),
        ),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "edit Child2 signature");
}

/// Trait used by two classes. Trait method return type changes — both users must be re-checked.
#[test]
fn test_watch_trait_used_by_multiple_classes() {
    let trait_v1 = "<?php\ntrait Logger {\n    public function log(): string { return 'log'; }\n}\n";
    let class_a = "<?php\nclass A {\n    use Logger;\n    public function run(): string { return $this->log(); }\n}\n";
    let class_b = "<?php\nclass B {\n    use Logger;\n    public function exec(): string { return $this->log(); }\n}\n";

    let mut db = make_database(vec![("src/Logger.php", trait_v1), ("src/A.php", class_a), ("src/B.php", class_b)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change trait method return type.
    let trait_v2 = "<?php\ntrait Logger {\n    public function log(): int { return 42; }\n}\n";
    db.update(FileId::new(b"src/Logger.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "trait return type changed");
}

/// Trait adds a new method — classes using the trait should see it.
#[test]
fn test_watch_trait_adds_method() {
    let trait_v1 = "<?php\ntrait Greet {\n    public function hello(): string { return 'hi'; }\n}\n";
    let class_code =
        "<?php\nclass MyClass {\n    use Greet;\n    public function run(): string { return $this->hello(); }\n}\n";

    let mut db = make_database(vec![("src/Greet.php", trait_v1), ("src/MyClass.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add a method to trait.
    let trait_v2 = "<?php\ntrait Greet {\n    public function hello(): string { return 'hi'; }\n    public function goodbye(): int { return 0; }\n}\n";
    db.update(FileId::new(b"src/Greet.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "trait added method");
}

/// Trait removes a method that a class calls.
#[test]
fn test_watch_trait_removes_method_used_by_class() {
    let trait_v1 = "<?php\ntrait Helper {\n    public function assist(): string { return 'help'; }\n    public function other(): void {}\n}\n";
    let class_code =
        "<?php\nclass Worker {\n    use Helper;\n    public function work(): string { return $this->assist(); }\n}\n";

    let mut db = make_database(vec![("src/Helper.php", trait_v1), ("src/Worker.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Remove assist method from trait.
    let trait_v2 = "<?php\ntrait Helper {\n    public function other(): void {}\n}\n";
    db.update(FileId::new(b"src/Helper.php"), Cow::Owned(trait_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "trait method removed");
}

/// Interface method signature changes — implementor becomes incompatible.
#[test]
fn test_watch_interface_method_signature_change() {
    let iface_v1 = "<?php\ninterface Renderable {\n    public function render(): string;\n}\n";
    let class_code =
        "<?php\nclass Page implements Renderable {\n    public function render(): string { return '<html>'; }\n}\n";

    let mut db = make_database(vec![("src/Renderable.php", iface_v1), ("src/Page.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Interface changes return type.
    let iface_v2 = "<?php\ninterface Renderable {\n    public function render(): int;\n}\n";
    db.update(FileId::new(b"src/Renderable.php"), Cow::Owned(iface_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "interface return type changed");

    // Revert.
    db.update(FileId::new(b"src/Renderable.php"), Cow::Owned(iface_v1.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "interface reverted");
}

/// Interface adds a new required method — implementor now missing it.
#[test]
fn test_watch_interface_adds_required_method() {
    let iface_v1 = "<?php\ninterface Cacheable {\n    public function getKey(): string;\n}\n";
    let class_code =
        "<?php\nclass Item implements Cacheable {\n    public function getKey(): string { return 'item'; }\n}\n";

    let mut db = make_database(vec![("src/Cacheable.php", iface_v1), ("src/Item.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add required method to interface.
    let iface_v2 =
        "<?php\ninterface Cacheable {\n    public function getKey(): string;\n    public function getTtl(): int;\n}\n";
    db.update(FileId::new(b"src/Cacheable.php"), Cow::Owned(iface_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "interface added method");
}

/// Multiple interfaces — class implements two, one changes.
#[test]
fn test_watch_class_implements_multiple_interfaces_one_changes() {
    let iface_a = "<?php\ninterface Readable {\n    public function read(): string;\n}\n";
    let iface_b = "<?php\ninterface Writable {\n    public function write(string $data): void;\n}\n";
    let class_code = concat!(
        "<?php\n",
        "class File implements Readable, Writable {\n",
        "    public function read(): string { return 'data'; }\n",
        "    public function write(string $data): void { echo $data; }\n",
        "}\n",
    );

    let mut db =
        make_database(vec![("src/Readable.php", iface_a), ("src/Writable.php", iface_b), ("src/File.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change Writable interface.
    let iface_b_v2 = "<?php\ninterface Writable {\n    public function write(string $data): int;\n}\n";
    db.update(FileId::new(b"src/Writable.php"), Cow::Owned(iface_b_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "one of two interfaces changed");
}

/// Parent constructor changes — child calling parent::__construct should be re-checked.
#[test]
fn test_watch_parent_constructor_changes() {
    let parent_v1 = "<?php\nclass Base {\n    public function __construct(public string $name) {}\n}\n";
    let child =
        "<?php\nclass Child extends Base {\n    public function __construct() { parent::__construct('default'); }\n}\n";

    let mut db = make_database(vec![("src/Base.php", parent_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent adds required parameter.
    let parent_v2 =
        "<?php\nclass Base {\n    public function __construct(public string $name, public int $age) {}\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(parent_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent constructor added param");
}

/// Constructor promotion — property type changes via constructor.
#[test]
fn test_watch_constructor_promoted_property_type_change() {
    let class_v1 = "<?php\nclass Config {\n    public function __construct(public string $value) {}\n    public function get(): string { return $this->value; }\n}\n";
    let user = "<?php\nfunction useConfig(): string { return (new Config('x'))->get(); }\n";

    let mut db = make_database(vec![("src/Config.php", class_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change promoted property type.
    let class_v2 = "<?php\nclass Config {\n    public function __construct(public int $value) {}\n    public function get(): int { return $this->value; }\n}\n";
    db.update(FileId::new(b"src/Config.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "promoted property type changed");
}

/// Class constant value/type changes.
#[test]
fn test_watch_class_constant_type_change() {
    let class_v1 = "<?php\nclass Settings {\n    public const string VERSION = '1.0';\n    public function getVersion(): string { return self::VERSION; }\n}\n";
    let user = "<?php\nfunction printVersion(): void { echo Settings::VERSION; }\n";

    let mut db = make_database(vec![("src/Settings.php", class_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change constant type.
    let class_v2 = "<?php\nclass Settings {\n    public const int VERSION = 2;\n    public function getVersion(): int { return self::VERSION; }\n}\n";
    db.update(FileId::new(b"src/Settings.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "constant type changed");
}

/// Enum case added/removed.
#[test]
fn test_watch_enum_case_added_removed() {
    let enum_v1 = "<?php\nenum Status: string {\n    case Active = 'active';\n    case Inactive = 'inactive';\n}\n";
    let user = "<?php\nfunction getStatus(): Status { return Status::Active; }\n";

    let mut db = make_database(vec![("src/Status.php", enum_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add a case.
    let enum_v2 = "<?php\nenum Status: string {\n    case Active = 'active';\n    case Inactive = 'inactive';\n    case Pending = 'pending';\n}\n";
    db.update(FileId::new(b"src/Status.php"), Cow::Owned(enum_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "enum case added");

    // Remove a case.
    let enum_v3 = "<?php\nenum Status: string {\n    case Active = 'active';\n}\n";
    db.update(FileId::new(b"src/Status.php"), Cow::Owned(enum_v3.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "enum cases removed");
}

/// File with multiple functions — one changes signature, other's issues preserved.
#[test]
fn test_watch_multi_function_file_one_changes() {
    let file_v1 = concat!(
        "<?php\n",
        "function alpha(): int { return 'not_int'; }\n",
        "function beta(): string { return 42; }\n",
    );

    let mut db = make_database(vec![("src/funcs.php", file_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - both have issues");

    // Change alpha's signature — beta's issues must persist.
    let file_v2 = concat!(
        "<?php\n",
        "function alpha(): string { return 'now_correct'; }\n",
        "function beta(): string { return 42; }\n",
    );
    db.update(FileId::new(b"src/funcs.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "alpha changed, beta preserved");
}

/// Mixed functions and classes in the same file.
#[test]
fn test_watch_mixed_functions_and_classes() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let file_v1 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function run(): float { return 1.0; }\n",
        "}\n",
        "function standalone(): int { return 'oops'; }\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/mixed.php", file_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change standalone function signature.
    let file_v2 = concat!(
        "<?php\n",
        "class Child extends Base {\n",
        "    public function run(): float { return 1.0; }\n",
        "}\n",
        "function standalone(): string { return 'fixed'; }\n",
    );
    db.update(FileId::new(b"src/mixed.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "function changed, class issues preserved");
}

/// Method visibility changes from public to private.
#[test]
fn test_watch_method_visibility_change() {
    let class_v1 = "<?php\nclass Service {\n    public function doWork(): void { echo 'work'; }\n}\n";
    let user = "<?php\nfunction callService(): void { (new Service())->doWork(); }\n";

    let mut db = make_database(vec![("src/Service.php", class_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - public");

    // Make method private.
    let class_v2 = "<?php\nclass Service {\n    private function doWork(): void { echo 'work'; }\n}\n";
    db.update(FileId::new(b"src/Service.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "method became private");
}

/// Class becomes final — existing child should error.
#[test]
fn test_watch_class_becomes_final() {
    let base_v1 = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base_v1), ("src/Child.php", child)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - non-final");

    // Make base final.
    let base_v2 = "<?php\nfinal class Base {\n    public function run(): string { return 'ok'; }\n}\n";
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "base became final");
}

/// Method becomes static.
#[test]
fn test_watch_method_becomes_static() {
    let class_v1 = "<?php\nclass Math {\n    public function add(int $a, int $b): int { return $a + $b; }\n}\n";
    let user = "<?php\nfunction calc(): int { return (new Math())->add(1, 2); }\n";

    let mut db = make_database(vec![("src/Math.php", class_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Make method static.
    let class_v2 = "<?php\nclass Math {\n    public static function add(int $a, int $b): int { return $a + $b; }\n}\n";
    db.update(FileId::new(b"src/Math.php"), Cow::Owned(class_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "method became static");
}

/// Four-level inheritance: change at top cascades all the way down.
#[test]
fn test_watch_four_level_inheritance_cascade() {
    let l1 = "<?php\nclass L1 {\n    public function method(): string { return 'l1'; }\n}\n";
    let l2 = "<?php\nclass L2 extends L1 {\n    public function method(): string { return 'l2'; }\n}\n";
    let l3 = "<?php\nclass L3 extends L2 {\n    public function method(): string { return 'l3'; }\n}\n";
    let l4 = "<?php\nclass L4 extends L3 {\n    public function method(): string { return 'l4'; }\n}\n";

    let mut db = make_database(vec![("src/L1.php", l1), ("src/L2.php", l2), ("src/L3.php", l3), ("src/L4.php", l4)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change L1 return type.
    db.update(
        FileId::new(b"src/L1.php"),
        Cow::Owned(b"<?php\nclass L1 {\n    public function method(): int { return 1; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "L1 return type changed — cascade to L2/L3/L4");
}

/// Diamond pattern: class implements two interfaces with same method, interface changes.
#[test]
fn test_watch_diamond_interfaces() {
    let iface_a = "<?php\ninterface A {\n    public function process(): string;\n}\n";
    let iface_b = "<?php\ninterface B {\n    public function process(): string;\n}\n";
    let class_code = "<?php\nclass Impl implements A, B {\n    public function process(): string { return 'ok'; }\n}\n";

    let mut db = make_database(vec![("src/A.php", iface_a), ("src/B.php", iface_b), ("src/Impl.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change interface A return type — now class is incompatible with A.
    db.update(
        FileId::new(b"src/A.php"),
        Cow::Owned(b"<?php\ninterface A {\n    public function process(): int;\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "interface A changed in diamond");
}

/// Class extends parent AND implements interface — both change.
#[test]
fn test_watch_class_with_parent_and_interface_both_change() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'base'; }\n}\n";
    let iface = "<?php\ninterface HasId {\n    public function getId(): int;\n}\n";
    let class_code = concat!(
        "<?php\n",
        "class Entity extends Base implements HasId {\n",
        "    public function run(): string { return 'entity'; }\n",
        "    public function getId(): int { return 1; }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/Base.php", base), ("src/HasId.php", iface), ("src/Entity.php", class_code)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Both parent and interface change simultaneously.
    db.update(
        FileId::new(b"src/Base.php"),
        Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
    );
    db.update(
        FileId::new(b"src/HasId.php"),
        Cow::Owned(b"<?php\ninterface HasId {\n    public function getId(): string;\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent and interface both changed");
}

/// One parent, many children. Parent changes — all children must be re-checked.
#[test]
fn test_watch_one_parent_many_children() {
    let base = "<?php\nclass Base {\n    public function method(): string { return 'base'; }\n}\n";
    let c1 = "<?php\nclass C1 extends Base {\n    public function method(): string { return 'c1'; }\n}\n";
    let c2 = "<?php\nclass C2 extends Base {\n    public function method(): string { return 'c2'; }\n}\n";
    let c3 = "<?php\nclass C3 extends Base {\n    public function method(): string { return 'c3'; }\n}\n";

    let mut db =
        make_database(vec![("src/Base.php", base), ("src/C1.php", c1), ("src/C2.php", c2), ("src/C3.php", c3)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Parent changes return type — all children become incompatible.
    db.update(
        FileId::new(b"src/Base.php"),
        Cow::Owned(b"<?php\nclass Base {\n    public function method(): int { return 1; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent changed — all children affected");
}

/// Two files with only functions. One function's return type changes.
#[test]
fn test_watch_standalone_function_return_type_cascade() {
    let lib = "<?php\nfunction helper(): int { return 42; }\n";
    let caller = "<?php\nfunction caller(): int { return helper() + 1; }\n";

    let mut db = make_database(vec![("src/lib.php", lib), ("src/caller.php", caller)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Change helper return type.
    db.update(
        FileId::new(b"src/lib.php"),
        Cow::Owned(b"<?php\nfunction helper(): string { return 'nope'; }\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "function return type changed");

    // Revert.
    db.update(FileId::new(b"src/lib.php"), Cow::Owned(lib.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "function reverted");
}

/// A class named only in a parameter's type changes its template's bound.
#[test]
fn test_watch_type_hinted_class_signature_change_reanalyzes_the_hinting_file() {
    let a =
        "<?php\nnamespace Lib;\n\nclass A\n{\n    /** @param B<int> $b */\n    public function f(B $b): void {}\n}\n";
    let mut db = make_database(vec![
        ("src/A.php", a),
        ("src/B.php", "<?php\nnamespace Lib;\n\n/** @template T */\nclass B\n{\n}\n"),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    db.update(
        FileId::new(b"src/B.php"),
        Cow::Owned(b"<?php\nnamespace Lib;\n\n/** @template T of string */\nclass B\n{\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "the type-hinted class's template now takes only strings");
}

/// A class named only in a parameter's type is deleted, then added back.
#[test]
fn test_watch_type_hinted_class_deleted_reports_it_missing_in_the_hinting_file() {
    let mut db = make_database(vec![
        ("src/A.php", "<?php\nnamespace Lib;\n\nclass A\n{\n    public function f(?B $b = null): void {}\n}\n"),
        ("src/B.php", "<?php\nnamespace Lib;\n\nclass B\n{\n}\n"),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    db.delete(FileId::new(b"src/B.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "the type-hinted class was deleted");

    db.add(File::new(
        Cow::Owned(b"src/B.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(b"<?php\nnamespace Lib;\n\nclass B\n{\n}\n".to_vec()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "the type-hinted class was added back");
}

/// A class-like that is renamed or deleted is read again by the files that name it alone: one whose signature names
/// it, one whose class extends it, and one whose body makes it. A file that never names it keeps its analysis, and
/// every file reports what a full analysis reports.
#[test]
fn test_watch_a_removed_class_analyzes_again_only_the_files_that_name_it() {
    let class = |name: &str| format!("<?php\nnamespace Lib;\n\nclass {name}\n{{\n}}\n");
    let hint = "<?php\nnamespace Lib;\n\nclass Hint\n{\n    public function f(?A $a = null): void {}\n}\n";
    let child = "<?php\nnamespace Lib;\n\nclass Child extends A\n{\n}\n";
    let make = "<?php\nnamespace Lib;\n\nfunction make(): object\n{\n    return new A();\n}\n";
    let other = "<?php\nnamespace Lib;\n\nclass Other\n{\n    public function g(): int { return 1; }\n}\n";
    let mut db = make_database(vec![
        ("src/A.php", class("A").as_str()),
        ("src/Hint.php", hint),
        ("src/Child.php", child),
        ("src/make.php", make),
        ("src/Other.php", other),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let [a, hint, child, make] =
        ["src/A.php", "src/Hint.php", "src/Child.php", "src/make.php"].map(|name| FileId::new(name.as_bytes()));

    db.update(a, Cow::Owned(class("Renamed").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([a, hint, child, make]), "the class was renamed");
    assert_matches_full(&service, &db, "the class was renamed");

    db.update(a, Cow::Owned(class("A").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "the class was named back");

    db.delete(a);
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([hint, child, make]), "the class was deleted");
    assert_matches_full(&service, &db, "the class was deleted");
}

/// A type no file declares is named by its lowercase name, as a plain PHP class of that name is, and a PHP# type by its
/// exact name. Declaring one, or removing it, reaches what named either, so each rebuild reports what a full analysis
/// of the same files reports: however `Row` uses the type, whatever the type is, whatever stood in its place before,
/// and whether `Row` shares its namespace or imports it.
#[test]
fn a_type_declared_after_the_file_that_names_it_is_checked_as_a_full_analysis_checks_it() {
    let users = [
        ("a parameter", "public class Row\n{\n    public string f(UserId id) => id.name();\n}"),
        ("a return type", "public class Row\n{\n    public UserId? f() => null;\n}"),
        ("a type argument", "public class Row\n{\n    public int f(List<UserId> ids) => ids.length;\n}"),
        ("a property", "public class Row\n{\n    private UserId? id = null;\n\n    public UserId? f() => this.id;\n}"),
        ("a body", "public class Row\n{\n    public string f() => new UserId().name();\n}"),
        ("a parent", "public class Row : UserId\n{\n}"),
        (
            "a grandparent",
            "public open class Row : UserId\n{\n}\n\npublic class Leaf : Row\n{\n    public string g() => this.name();\n}",
        ),
    ];
    let types = [
        ("an open class", "public open class UserId\n{\n    public string name() => \"a\";\n}\n"),
        ("an abstract class", "public abstract class UserId\n{\n    public string name() => \"a\";\n}\n"),
        ("an interface", "public interface UserId\n{\n    string name();\n}\n"),
    ];
    let starts = ["a type that does not parse", "no file", "a plain PHP class", "a plain PHP class in another case"];
    let id = FileId::new(b"src/UserId.sharp");
    let mut wrong = Vec::new();

    for (import, namespace) in [("", "App"), ("import App.Ids.UserId;\n\n", "App.Ids")] {
        let plain_namespace = namespace.replace('.', "\\");
        let other = format!("<?php\nnamespace {plain_namespace};\n\nclass Other {{ public const B = 1; }}\n");
        let broken =
            format!("namespace {namespace};\n\npublic clss UserId\n{{\n    public string name( => \"a\";\n}}\n");
        let plain = |name: &str| {
            format!(
                "<?php\nnamespace {plain_namespace};\n\nclass {name}\n{{\n    public const A = Other::B;\n    public ?Other $o = null;\n\n    public function name(): int {{ return Other::B; }}\n}}\n"
            )
        };

        for (used_as, row) in users {
            let row = format!("namespace App;\n\n{import}{row}\n");
            for (kind, declaration) in types {
                let declaration = format!("namespace {namespace};\n\n{declaration}");
                for before in starts {
                    let first = match before {
                        "a type that does not parse" => Some(("src/UserId.sharp", broken.clone())),
                        "a plain PHP class" => Some(("src/Old.php", plain("UserId"))),
                        "a plain PHP class in another case" => Some(("src/Old.php", plain("Userid"))),
                        _ => None,
                    };
                    let mut files = vec![("src/Row.sharp", row.as_str()), ("src/Other.php", other.as_str())];
                    if let Some((name, text)) = &first {
                        files.push((name, text.as_str()));
                    }
                    let mut db = make_database(files);
                    let mut service = make_watch_service(&db);
                    service.analyze().expect("Initial analysis failed.");
                    let mut check = |db: &Database<'_>, step: &str| {
                        service.update_database(db.read_only());
                        service.analyze_incremental(None).expect("Incremental analysis failed.");
                        let full = make_watch_service(db).analyze().expect("Full analysis failed.");
                        let (only_kept, only_full) = diff_issues(&service.last_issues().unwrap(), &full.issues);
                        if !only_kept.is_empty() || !only_full.is_empty() {
                            wrong.push(format!(
                                "UserId in {namespace}, {kind} used as {used_as}, after {before}, {step}\n     kept only: {only_kept:?}\n     full only: {only_full:?}"
                            ));
                        }
                    };

                    if db.get(&id).is_ok() {
                        db.update(id, Cow::Owned(declaration.clone().into_bytes()));
                    } else {
                        db.add(File::new(
                            Cow::Borrowed(b"src/UserId.sharp"),
                            FileType::Host,
                            None,
                            Cow::Owned(declaration.clone().into_bytes()),
                        ));
                    }
                    check(&db, "declared");
                    db.update(
                        FileId::new(b"src/Other.php"),
                        Cow::Owned(other.replace("B = 1", "B = 'y'").into_bytes()),
                    );
                    check(&db, "another file edited");
                    if before == "a type that does not parse" {
                        db.update(id, Cow::Owned(broken.clone().into_bytes()));
                    } else {
                        db.delete(id);
                    }
                    check(&db, "the declaration undone");
                }
            }
        }
    }

    assert!(wrong.is_empty(), "{} rebuilds differ from a full analysis:\n{}", wrong.len(), wrong.join("\n"));
}

/// A type declared before and after an edit changes neither of its names, so a save inside it analyzes again its own
/// file alone.
#[test]
fn a_save_inside_a_declared_type_analyzes_again_its_own_file() {
    let class = |name: &str| {
        format!("namespace App;\n\npublic class UserId\n{{\n    public string name() => \"{name}\";\n}}\n")
    };
    let row = "namespace App;\n\npublic class Row\n{\n    public string f(UserId id) => id.name();\n}\n";
    let mut db = make_database(vec![("src/UserId.sharp", class("a").as_str()), ("src/Row.sharp", row)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    let id = FileId::new(b"src/UserId.sharp");

    db.update(id, Cow::Owned(class("b").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental analysis failed.");

    assert_eq!(service.work().analyzed_files, HashSet::from_iter([id]));
    assert_matches_full(&service, &db, "a body edited");
}

/// Every recorded reference names a class-like or function by the lowercase name its declaration has, however
/// the code wrote it, because the warm path finds changes by the declaration's name. Only a global constant
/// keeps its case, as its declaration does.
#[test]
fn test_references_name_class_likes_and_functions_by_their_lowercase_names() {
    let declarations = "<?php\nnamespace App;\n\n#[\\Attribute]\nclass Marker {}\n\nclass Item\n{\n    public const KIND = 1;\n}\n\nclass BaseBox {}\n\ninterface Sized {}\n\nfunction helper(): int { return 1; }\n\nconst Limit = 3;\n";
    let user = "<?php\nnamespace App;\n\n#[MARKER]\nconst Size = 2;\n\nenum Mode\n{\n    #[MARKER]\n    case On;\n}\n\n#[MARKER]\nfinal class Box extends BASEBOX implements SIZED\n{\n    #[MARKER]\n    public const Shape = 1;\n\n    #[MARKER]\n    public ITEM $item;\n\n    public function __construct(#[MARKER] ITEM $item)\n    {\n        $this->item = $item;\n    }\n\n    /**\n     * @param list<ITEM> $items\n     * @param ITEM::KIND $kind\n     */\n    #[MARKER]\n    public function fill(array $items, int $kind, ?MISSING $missing = null): ITEM\n    {\n        return $items[0] ?? new ITEM();\n    }\n\n    public function size(): int\n    {\n        return HELPER() + Limit + ITEM::KIND + strlen(ITEM::class);\n    }\n}\n";
    let sharp = "namespace App;\n\nclass Report\n{\n    public static string kind()\n    {\n        return typeof(Item);\n    }\n}\n";
    let db = make_database(vec![
        ("src/declarations.php", declarations),
        ("src/user.php", user),
        ("src/report.sharp", sharp),
    ]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Analysis failed.");

    let codebase = &service.codebase();
    let mut written_case = Vec::new();
    service.symbol_references().for_each_reference(|origin, target, kind| {
        let names_a_constant = target.1.is_empty() && codebase.constants.contains_key(&target.0);
        if !names_a_constant && target.0 != mago_word::ascii_lowercase_word(target.0.as_bytes()) {
            written_case.push(format!("{origin:?} -> {target:?} ({kind:?})"));
        }
    });

    assert!(written_case.is_empty(), "references keep the written case:\n{}", written_case.join("\n"));
}

/// Create a class, add a child in another cycle, then modify parent, then delete child.
#[test]
fn test_watch_lifecycle_create_inherit_modify_delete() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial — base only");

    // Add a child.
    let child = "<?php\nclass Child extends Base {\n    public function run(): string { return 'child'; }\n    private function secret(): void {}\n}\n";
    db.add(File::new(
        Cow::Owned(b"src/Child.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(child.as_bytes().to_vec()),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child added");

    // Modify parent return type.
    db.update(
        FileId::new(b"src/Base.php"),
        Cow::Owned(b"<?php\nclass Base {\n    public function run(): int { return 42; }\n}\n".to_vec()),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent modified after child added");

    // Delete child.
    db.delete(FileId::new(b"src/Child.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child deleted");

    // Revert parent.
    db.update(FileId::new(b"src/Base.php"), Cow::Owned(base.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "parent reverted after child deleted");
}

/// Back-to-back file additions then deletion of all at once.
#[test]
fn test_watch_add_multiple_files_then_delete_all() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";

    let mut db = make_database(vec![("src/Base.php", base)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Add three children at once.
    for name in ["src/A.php", "src/B.php", "src/C.php"] {
        let content = format!(
            "<?php\nclass {} extends Base {{\n    public function run(): float {{ return 1.0; }}\n}}\n",
            &name[4..5]
        );
        db.add(File::new(Cow::Owned(name.as_bytes().to_vec()), FileType::Host, None, Cow::Owned(content.into_bytes())));
    }
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "three children added");

    // Delete all three at once.
    for name in ["src/A.php", "src/B.php", "src/C.php"] {
        db.delete(FileId::new(name.as_bytes()));
    }
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "all children deleted");
}

/// Swap class between two files (move A→B and B→A simultaneously).
#[test]
fn test_watch_swap_classes_between_files() {
    let file_a_v1 = "<?php\nclass Alpha {\n    public function name(): string { return 'alpha'; }\n}\n";
    let file_b_v1 = "<?php\nclass Beta {\n    public function name(): string { return 'beta'; }\n}\n";
    let user = "<?php\nfunction test(): string { return (new Alpha())->name() . (new Beta())->name(); }\n";

    let mut db = make_database(vec![("src/a.php", file_a_v1), ("src/b.php", file_b_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Swap: Alpha goes to b.php, Beta goes to a.php.
    let file_a_v2 = "<?php\nclass Beta {\n    public function name(): string { return 'beta'; }\n}\n";
    let file_b_v2 = "<?php\nclass Alpha {\n    public function name(): string { return 'alpha'; }\n}\n";
    db.update(FileId::new(b"src/a.php"), Cow::Owned(file_a_v2.as_bytes().to_vec()));
    db.update(FileId::new(b"src/b.php"), Cow::Owned(file_b_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "classes swapped between files");
}

/// Rename a class (old class disappears, new class appears in same file).
#[test]
fn test_watch_rename_class() {
    let file_v1 = "<?php\nclass OldName {\n    public function run(): string { return 'ok'; }\n}\n";
    let user = "<?php\nfunction test(): string { return (new OldName())->run(); }\n";

    let mut db = make_database(vec![("src/class.php", file_v1), ("src/user.php", user)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Rename class.
    let file_v2 = "<?php\nclass NewName {\n    public function run(): string { return 'ok'; }\n}\n";
    db.update(FileId::new(b"src/class.php"), Cow::Owned(file_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "class renamed");
}

/// Rapid alternation: delete, re-add, modify, revert over multiple cycles.
#[test]
fn test_watch_chaotic_lifecycle() {
    let base = "<?php\nclass Base {\n    public function run(): string { return 'ok'; }\n}\n";
    let child_original = "<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n    private function unused(): void {}\n}\n";

    let mut db = make_database(vec![("src/Base.php", base), ("src/Child.php", child_original)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Delete child.
    db.delete(FileId::new(b"src/Child.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child deleted");

    // Re-add child with different content.
    db.add(File::new(
        Cow::Owned(b"src/Child.php".to_vec()),
        FileType::Host,
        None,
        Cow::Owned(
            b"<?php\nclass Child extends Base {\n    public function run(): string { return 'compatible'; }\n}\n"
                .to_vec(),
        ),
    ));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child re-added compatible");

    // Modify child to be incompatible again.
    db.update(FileId::new(b"src/Child.php"), Cow::Owned(child_original.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "child made incompatible again");

    // Modify base at the same time as child.
    db.update(
        FileId::new(b"src/Base.php"),
        Cow::Owned(b"<?php\nclass Base {\n    public function run(): float { return 0.5; }\n}\n".to_vec()),
    );
    db.update(
        FileId::new(b"src/Child.php"),
        Cow::Owned(
            b"<?php\nclass Child extends Base {\n    public function run(): float { return 1.0; }\n}\n".to_vec(),
        ),
    );
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "both changed to be compatible");
}

/// Body-only change in a file with a closure whose parameter references another class.
/// Reproduces a bug where closure/arrow function type references were never populated
/// in the targeted incremental path, leaving TReference::Symbol entries unresolved.
#[test]
fn test_watch_body_change_closure_with_typed_param() {
    let exception_class = "<?php\nclass MyException extends \\Exception {\n    public function getDetails(): string { return 'details'; }\n}\n";
    let service_v1 = concat!(
        "<?php\nclass Service {\n",
        "    public function run(): void {\n",
        "        $handler = function(MyException $e): string {\n",
        "            return $e->getDetails();\n",
        "        };\n",
        "    }\n",
        "}\n",
    );

    let mut db = make_database(vec![("src/MyException.php", exception_class), ("src/Service.php", service_v1)]);
    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial");

    // Body-only change: modify the closure body but keep the signature identical.
    let service_v2 = concat!(
        "<?php\nclass Service {\n",
        "    public function run(): void {\n",
        "        $handler = function(MyException $e): string {\n",
        "            return $e->getDetails() . ' extra';\n",
        "        };\n",
        "    }\n",
        "}\n",
    );
    db.update(FileId::new(b"src/Service.php"), Cow::Owned(service_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "body change in closure with typed param");
}

fn make_db_with_types(files: Vec<(&[u8], FileType, &[u8])>) -> Database<'static> {
    let config = DatabaseConfiguration {
        workspace: Cow::Owned(Path::new("/test").to_path_buf()),
        paths: vec![Cow::Borrowed(b"src")],
        includes: vec![],
        patches: vec![],
        excludes: vec![],
        extensions: vec![Cow::Borrowed(b"php")],
        glob: mago_database::GlobSettings::default(),
    };
    let mut db = Database::new(config);
    for (name, file_type, contents) in files {
        db.add(File::new(Cow::Owned(name.to_vec()), file_type, None, Cow::Owned(contents.to_vec())));
    }
    db
}

/// After a patch changes its declared return type, host classes that override
/// the patched method must be re-analyzed against the new type.
#[test]
fn test_watch_patch_return_type_change_propagates_to_host() {
    let vendor = b"<?php\nclass VendorBase {\n    public function compute(): mixed {}\n}\n";
    let patch_v1 = b"<?php\nclass VendorBase {\n    public function compute(): string {}\n}\n";
    let host =
        b"<?php\nclass MyImpl extends VendorBase {\n    public function compute(): string { return 'hello'; }\n}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/VendorBase.php", FileType::Vendored, vendor),
        (b"patches/VendorBase.php", FileType::Patch, patch_v1),
        (b"src/MyImpl.php", FileType::Host, host),
        (b"src/Other.php", FileType::Host, b"<?php\nfunction other(): int { return 1; }\n"),
    ]);
    let rechecked = HashSet::from_iter([FileId::new(b"src/MyImpl.php")]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - patches declare string return");

    // Patch changes declared return type from string to int — child's string override is now incompatible.
    let patch_v2 = "<?php\nclass VendorBase {\n    public function compute(): int {}\n}\n";
    db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    {
        let mut fresh = make_watch_service(&db);
        let full = fresh.analyze().expect("Full analysis failed.");
        assert!(!full.issues.is_empty(), "Expected at least one issue after patch changes return type to int");
    }
    assert_eq!(service.work().analyzed_files, rechecked, "patch changed return type to int");
    assert_matches_full(&service, &db, "patch changed return type to int");

    // Revert patch.
    db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v1.to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(service.work().analyzed_files, rechecked, "patch reverted to string");
    assert_matches_full(&service, &db, "patch reverted to string");
}

/// Same scenario but the patch only changes its PHPDoc return annotation, not the PHP return
/// type hint. The file-signature differ would see no change (signature_hash unchanged), so the
/// patch-change fix must inject the patched symbols into diff.get_changed() to trigger cascade.
#[test]
fn test_watch_patch_phpdoc_only_change_propagates_to_host() {
    let vendor = b"<?php\nclass VendorBase {\n    public function compute(): mixed {}\n}\n";
    let patch_v1 =
        b"<?php\nclass VendorBase {\n    /** @return string */\n    public function compute(): mixed {}\n}\n";
    let host =
        b"<?php\nclass MyImpl extends VendorBase {\n    public function compute(): string { return 'hello'; }\n}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/VendorBase.php", FileType::Vendored, vendor),
        (b"patches/VendorBase.php", FileType::Patch, patch_v1),
        (b"src/MyImpl.php", FileType::Host, host),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - patch phpdoc says string");

    // Change only the PHPDoc annotation — PHP return hint stays mixed.
    let patch_v2 = "<?php\nclass VendorBase {\n    /** @return int */\n    public function compute(): mixed {}\n}\n";
    db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    {
        let mut fresh = make_watch_service(&db);
        let full = fresh.analyze().expect("Full analysis failed.");
        assert!(!full.issues.is_empty(), "Expected at least one issue after patch PHPDoc changes to @return int");
    }
    assert_matches_full(&service, &db, "patch phpdoc changed to int");

    // Revert.
    db.update(FileId::new(b"patches/VendorBase.php"), Cow::Owned(patch_v1.to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "patch phpdoc reverted to string");
}

/// Deleting a patch must revert the refinements it folded into the vendor baseline. The patch
/// changes `compute()`'s return type to `int`, which makes the host's `return $v->compute()`
/// (declared `string`) an error. Once the patch file is gone the vendor's `string` is restored
/// and the error must clear — a stale patched type would keep it.
#[test]
fn test_watch_patch_deleted_reverts_to_vendor() {
    let vendor = b"<?php\nclass VendorBase {\n    public function compute(): string { return ''; }\n}\n";
    let patch = b"<?php\nclass VendorBase {\n    public function compute(): int {}\n}\n";
    let host = b"<?php\nclass MyImpl {\n    public function run(VendorBase $v): string {\n        return $v->compute();\n    }\n}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/VendorBase.php", FileType::Vendored, vendor),
        (b"patches/VendorBase.php", FileType::Patch, patch),
        (b"src/MyImpl.php", FileType::Host, host),
        (b"src/Other.php", FileType::Host, b"<?php\nfunction other(): int { return 1; }\n"),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    {
        let mut fresh = make_watch_service(&db);
        let full = fresh.analyze().expect("Full analysis failed.");
        assert!(!full.issues.is_empty(), "Expected a return-type error while the patch makes compute() return int");
    }
    assert_matches_full(
        &service,
        &db,
        "initial - patch makes compute() return int, host returning it as string is an error",
    );

    // Delete the patch — compute() reverts to the vendor's `string`, so the host is correct again.
    db.delete(FileId::new(b"patches/VendorBase.php"));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_eq!(service.work().analyzed_files, HashSet::from_iter([FileId::new(b"src/MyImpl.php")]));
    assert_matches_full(&service, &db, "patch deleted, return-type error must clear");
}

/// Mirrors the user's play directory: Base (vendor) → Child extends Base (vendor, no method)
/// → patch refines Child with @return bool → Borked extends Child returning 123 (host).
/// Changing the patch's @return bool to @return int must clear the type-mismatch error.
#[test]
fn test_watch_patch_application_on_intermediate_class() {
    let vendor = b"<?php\nclass Base {\n    /** @return mixed */\n    public function does_it() { return 4; }\n}\nclass Child extends Base {\n}\n";
    let patch_v1 =
        b"<?php\nclass Child extends Base {\n    /** @return bool */\n    abstract public function does_it();\n}\n";
    let host = b"<?php\nclass Borked extends Child {\n    public function does_it() { return 123; }\n}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/vendor.php", FileType::Vendored, vendor),
        (b"patches/patches.php", FileType::Patch, patch_v1),
        (b"src/Borked.php", FileType::Host, host),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - patch says @return bool, 123 is an error");

    // Patch changes @return bool to @return int — Borked returning 123 is now compatible.
    let patch_v2 =
        "<?php\nclass Child extends Base {\n    /** @return int */\n    abstract public function does_it();\n}\n";
    db.update(FileId::new(b"patches/patches.php"), Cow::Owned(patch_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "patch phpdoc changed to @return int, type-mismatch should clear");

    // Revert.
    db.update(FileId::new(b"patches/patches.php"), Cow::Owned(patch_v1.to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "patch reverted to @return bool, error should return");
}

/// When a vendor file is updated to remove a method that a patch overrides, the patch
/// is now introducing a method that does not exist in the vendor and must be flagged.
#[test]
fn test_watch_vendor_removes_method_patch_becomes_new_method() {
    let vendor_v1 = b"<?php\nclass VendorClass {\n    public function existing(): void {}\n    public function willDisappear(): void {}\n}\n";
    let patch = b"<?php\nclass VendorClass {\n    public function willDisappear(): string { return 'patched'; }\n}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/VendorClass.php", FileType::Vendored, vendor_v1),
        (b"patches/VendorClass.php", FileType::Patch, patch),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - patch overrides existing vendor method, no error");

    // Vendor removes the method — patch now introduces a brand-new method and must be flagged.
    let vendor_v2 = "<?php\nclass VendorClass {\n    public function existing(): void {}\n}\n";
    db.update(FileId::new(b"vendor/VendorClass.php"), Cow::Owned(vendor_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    {
        let mut fresh = make_watch_service(&db);
        let full = fresh.analyze().expect("Full analysis failed.");
        assert!(!full.issues.is_empty(), "Expected patch-introduces-new-method issue after vendor removes the method");
    }
    assert_matches_full(&service, &db, "vendor removed method, patch must be flagged");

    // Revert vendor — patch is patching an existing method again, no error.
    db.update(FileId::new(b"vendor/VendorClass.php"), Cow::Owned(vendor_v1.to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "vendor reverted, patch-introduces-new-method clears");
}

/// Same as the class-method case but for a free function: vendor removes a function that
/// the patch targets, so the patch is now introducing a function that does not exist.
#[test]
fn test_watch_vendor_removes_function_patch_becomes_orphan() {
    let vendor_v1 =
        b"<?php\nfunction vendor_existing(): void {}\nfunction vendor_will_disappear(): string { return 'hi'; }\n";
    let patch = b"<?php\n/** @return non-empty-string */\nfunction vendor_will_disappear(): string {}\n";

    let mut db = make_db_with_types(vec![
        (b"vendor/funcs.php", FileType::Vendored, vendor_v1),
        (b"patches/funcs.php", FileType::Patch, patch),
    ]);

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_matches_full(&service, &db, "initial - patch overrides existing vendor function, no error");

    // Vendor removes the function — patch is now an orphan and must be flagged.
    let vendor_v2 = "<?php\nfunction vendor_existing(): void {}\n";
    db.update(FileId::new(b"vendor/funcs.php"), Cow::Owned(vendor_v2.as_bytes().to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    {
        let mut fresh = make_watch_service(&db);
        let full = fresh.analyze().expect("Full analysis failed.");
        assert!(!full.issues.is_empty(), "Expected orphan-patch-function issue after vendor removes the function");
    }
    assert_matches_full(&service, &db, "vendor removed function, patch must be flagged as orphan");

    // Revert vendor — patch targets an existing function again, no error.
    db.update(FileId::new(b"vendor/funcs.php"), Cow::Owned(vendor_v1.to_vec()));
    service.update_database(db.read_only());
    service.analyze_incremental(None).expect("Incremental failed.");
    assert_matches_full(&service, &db, "vendor reverted, orphan-patch-function clears");
}

/// A patch whose parameter names do not line up with the original would apply its refined
/// types to the wrong parameters by position. That can signal a wrong parameter order or a
/// patch drifting out of sync with the vendor, so the patch is skipped and the mismatch is
/// reported rather than misapplied silently.
#[test]
fn test_watch_patch_parameter_name_mismatch_is_rejected() {
    let vendor = b"<?php\nfunction vendor_fn(string $a, int $b): void {}\n";
    // The patch renames the first parameter, so position 1 no longer matches by name.
    let patch =
        b"<?php\n/** @param non-empty-string $renamed */\nfunction vendor_fn(string $renamed, int $b): void {}\n";

    let db = make_db_with_types(vec![
        (b"vendor/funcs.php", FileType::Vendored, vendor),
        (b"patches/funcs.php", FileType::Patch, patch),
    ]);

    let mut service = make_watch_service(&db);
    let result = service.analyze().expect("Initial analysis failed.");
    assert!(
        result.issues.iter().any(|i| i.code.as_deref() == Some("patch-function-parameter-name-mismatch")),
        "Expected a parameter-name-mismatch diagnostic, got: {:?}",
        result.issues.iter().map(|i| i.code.clone()).collect::<Vec<_>>()
    );
}

/// A framework model whose interface and trait take type arguments, as Eloquent's `Model` does, under a PHP# base
/// class that several PHP# subclasses of one shape extend. Each edit of the base class's members fills the
/// subclasses again, and after each one every class-like holds what a full analysis gives it, the type arguments
/// it passes up and the methods it inherits included, and each analysis reports what a full one does, on one thread
/// and on many.
#[test]
fn test_watch_base_class_edits_give_each_subclass_of_a_generic_model_the_full_analysis() {
    const MODEL: &[u8] = b"<?php\nnamespace Framework;\n\n/**\n * @template TKey of array-key\n * @template TValue\n */\ninterface Arrayable\n{\n    /** @return array<TKey, TValue> */\n    public function toArray(): array;\n}\n\n/**\n * @template TKey of array-key\n * @template TItem\n */\nclass Collection\n{\n    /** @param array<TKey, TItem> $items */\n    public function __construct(public array $items = []) {}\n}\n\n/** @template TCollection of Collection */\ntrait HasCollection\n{\n    /**\n     * @param array<array-key, static> $models\n     * @return TCollection\n     */\n    public function newCollection(array $models = []): Collection\n    {\n        return new Collection($models);\n    }\n}\n\n/** @implements Arrayable<string, mixed> */\nabstract class Model implements Arrayable\n{\n    /** @use HasCollection<Collection<int, static>> */\n    use HasCollection;\n\n    /** @return array<string, mixed> */\n    public function toArray(): array\n    {\n        return [];\n    }\n\n    /** @param array<string, mixed> $attributes */\n    public function fill(array $attributes): static\n    {\n        return $this;\n    }\n}\n";
    let base = |version: usize| {
        format!(
            "namespace App.Shop;\n\nimport Framework.Model;\n\npublic abstract class Record : Model\n{{\n    public int version{version}() => {version};\n}}\n"
        )
    };
    let subclass = |name: &str| format!("namespace App.Shop;\n\npublic class {name} : Record\n{{\n}}\n");
    let names = ["Order", "Line", "Refund", "Invoice", "Payment", "Shipment"];
    let files: Vec<(String, FileType, Vec<u8>)> =
        std::iter::once(("vendor/framework/Model.php".to_owned(), FileType::Vendored, MODEL.to_vec()))
            .chain(std::iter::once(("src/App/Shop/Record.sharp".to_owned(), FileType::Host, base(1).into_bytes())))
            .chain(
                names
                    .iter()
                    .map(|name| (format!("src/App/Shop/{name}.sharp"), FileType::Host, subclass(name).into_bytes())),
            )
            .collect();
    let record = FileId::new(b"src/App/Shop/Record.sharp");

    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new().num_threads(threads).build().expect("the pool builds").install(|| {
            let mut db = make_db_with_types(
                files.iter().map(|(name, kind, code)| (name.as_bytes(), *kind, code.as_slice())).collect(),
            );
            let mut service = make_watch_service(&db);
            service.analyze().expect("Initial analysis failed.");
            assert_matches_full(&service, &db, &format!("{threads} threads, before an edit"));

            for version in 2..=6 {
                db.update(record, Cow::Owned(base(version).into_bytes()));
                service.update_database(db.read_only());
                service.analyze_incremental(Some(&[record])).expect("Incremental analysis failed.");
                assert_matches_full(&service, &db, &format!("{threads} threads, edit {version}"));
                let mut fresh = make_watch_service(&db);
                fresh.analyze().expect("Full analysis failed.");
                for name in names.iter().chain(&["Record"]) {
                    let key = mago_word::word(format!("App\\Shop\\{name}").as_bytes());
                    assert!(
                        service.codebase().class_likes.get(&key) == fresh.codebase().class_likes.get(&key),
                        "{threads} threads, edit {version}: `{name}` differs from a full analysis"
                    );
                }
            }
        });
    }
}

/// Spec section 7: a save checks each call against a `when` that a save added, removed or left alone, as a clean
/// compile does.
#[test]
fn a_when_added_kept_or_removed_on_a_save_checks_its_calls_as_a_clean_compile_does() {
    let hotel = |when: &str| {
        format!("namespace App;\n\npublic class Hotel\n{{\n    public void nights(int count){when} {{}}\n}}\n")
    };
    let desk = |count: &str| {
        format!(
            "namespace App;\n\npublic class Desk\n{{\n    public void book(Hotel hotel) {{ hotel.nights({count}); }}\n}}\n"
        )
    };
    let (hotel_id, desk_id) = (FileId::new(b"src/Hotel.sharp"), FileId::new(b"src/Desk.sharp"));
    let mut db = make_database(vec![("src/Hotel.sharp", &hotel("")), ("src/Desk.sharp", &desk("0"))]);
    let errors = |service: &IncrementalAnalysisService| {
        service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .filter(|issue| issue.code.as_deref() == Some("unshown-condition"))
            .count()
    };

    let mut service = make_watch_service(&db);
    service.analyze().expect("Initial analysis failed.");
    assert_eq!(errors(&service), 0);

    for (file_id, code, expected, step) in [
        (hotel_id, hotel(" when count > 0"), 1, "the `when` is added"),
        (desk_id, desk("-1"), 1, "the caller changes under the `when`"),
        (hotel_id, hotel(""), 0, "the `when` is removed"),
        (desk_id, desk("0"), 0, "the caller changes with no `when`"),
    ] {
        db.update(file_id, Cow::Owned(code.into_bytes()));
        service.update_database(db.read_only());
        service.analyze_incremental(Some(&[file_id])).expect("Incremental analysis failed.");
        assert_eq!(errors(&service), expected, "{step}");
        assert_matches_full(&service, &db, step);
    }
}

/// A save that changes the constructor of an attribute many classes carry prints what a clean compile does, also the
/// errors of those classes that read other files.
#[test]
fn a_widely_used_attribute_constructor_edit_prints_what_a_clean_compile_does() {
    let label = |parameters: &str| {
        format!("<?php\n#[Attribute]\nfinal class Label {{ public function __construct({parameters}) {{}} }}\n")
    };
    let contract = concat!(
        "<?php\n",
        "abstract class Contract { abstract public function name(): string; public function size(): int { return 1; } }\n",
        "final class Parcel { public function weigh(int $grams): int { return $grams; } }\n",
    );
    let unimplemented = "<?php\n#[Label('a')]\nfinal class Unimplemented extends Contract {}\n";
    let calls = concat!(
        "<?php\n",
        "#[Label('b')]\n",
        "final class Calls extends Contract {\n",
        "    #[Override] public function weight(): int { return 1; }\n",
        "    public function name(): string { return $this->size(); }\n",
        "    public function send(Parcel $parcel): void { $parcel->weigh('one'); $parcel->missing(); echo $parcel->lost; }\n",
        "}\n",
    );
    let worker = "namespace App;\n\npublic interface Worker\n{\n    async int run();\n}\n";
    let waits = concat!(
        "namespace App;\n\nimport Label;\n\n",
        "[Label(\"c\")]\npublic class Waits : Worker\n{\n",
        "    public int run() => 1;\n",
        "    public void go(Worker worker) { worker.run(); }\n",
        "}\n",
    );
    let label_id = FileId::new(b"src/Label.php");
    let mut db = make_database(vec![
        ("src/Label.php", label("public string $text").as_str()),
        ("src/Contract.php", contract),
        ("src/Unimplemented.php", unimplemented),
        ("src/Calls.php", calls),
        ("src/Worker.sharp", worker),
        ("src/Waits.sharp", waits),
    ]);

    let mut service = make_watch_service(&db);
    let initial = service.analyze().expect("Initial analysis failed.");
    let codes: std::collections::BTreeSet<&str> =
        initial.issues.iter().filter_map(|issue| issue.code.as_deref()).collect();
    for code in [
        "async-not-awaited",
        "incompatible-async-modifier",
        "invalid-argument",
        "invalid-override-attribute",
        "invalid-return-statement",
        "non-existent-method",
        "non-existent-property",
        "unimplemented-abstract-method",
    ] {
        assert!(codes.contains(code), "the project has a `{code}` error, and it has {codes:?}");
    }

    db.update(label_id, Cow::Owned(label("public string $text, int $size = 1").into_bytes()));
    service.update_database(db.read_only());
    service.analyze_incremental(Some(&[label_id])).expect("Incremental analysis failed.");
    assert_matches_full(&service, &db, "Label's constructor takes a size");
}
