#![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]

use mago_orchestrator::Orchestrator;
use std::borrow::Cow;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use mago_allocator::LocalArena;
use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::plugin::create_registry_with_plugins;
use mago_codex::metadata::CodebaseMetadata;
use mago_composer::autoload::Autoload;
use mago_composer::autoload::vendor_folder;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::ReadDatabase;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::exclusion::Exclusion;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::loader::DatabaseLoader;
use mago_database::loader::Filesystems;
use mago_database::loader::ListedFolders;
use mago_database::loader::Listing;
use mago_database::loader::Status;
use mago_database::loader::mark_sharp_file;
use mago_database::loader::plain_php_package_folders;
use mago_database::loader::read_listed;
use mago_database::membership::CanonicalFolders;
use mago_database::membership::WorkspaceMatcher;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_sharp_bridge::unit::COMPILED_FOLDER;
use mago_orchestrator::service::format::FileFormatStatus;
use mago_orchestrator::service::format::FormatService;
use mago_orchestrator::service::guard::GuardService;
use mago_orchestrator::service::lint::LintService;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings as AnalyzerSettings;
use mago_database::DatabaseReader;
use mago_database::GlobSettings;
use mago_formatter::settings::FormatSettings;
use mago_guard::settings::Settings as GuardSettings;
use mago_linter::settings::Settings as LinterSettings;
use mago_php_version::PHPVersion;
use mago_reporting::IssueCollection;
use mago_syntax::settings::ParserSettings;

use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;

const HEADER: &str = "<?php\n\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\n\nreturn array(\n";

fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// The vendor files an analysis of [`project`] reads, by their paths from its root.
const READ: [&str; 3] =
    ["vendor/acme/money/src/Amount.php", "vendor/acme/money/src/Money.php", "vendor/acme/money/helpers.php"];

/// A project whose `src/Shop.php` reaches `Acme\Money` and calls `acme_loaded()` and `acme_unloaded()`, with the
/// package `acme/money` in its vendor folder and the maps Composer writes for it: `Money` extends `Amount`, nothing
/// reaches `Ledger`, and `helpers.php`, which Composer loads up front, declares `acme_loaded()`, while
/// `functions.php`, which it doesn't load, declares `acme_unloaded()`. [`READ`] names the three files an analysis of
/// the project reads.
fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path();
    write(
        root_path,
        "src/Shop.php",
        "<?php\n\nnamespace App;\n\nuse Acme\\Money;\n\nfunction total(Money $money): int {\n    acme_loaded();\n    acme_unloaded();\n\n    return $money->cents();\n}\n",
    );
    write(
        root_path,
        "vendor/acme/money/src/Amount.php",
        "<?php\n\nnamespace Acme;\n\nclass Amount {\n    public function cents(): int { return 1; }\n}\n",
    );
    write(
        root_path,
        "vendor/acme/money/src/Money.php",
        "<?php\n\nnamespace Acme;\n\nfinal class Money extends Amount {}\n",
    );
    write(root_path, "vendor/acme/money/src/Ledger.php", "<?php\n\nnamespace Acme;\n\nfinal class Ledger {}\n");
    write(root_path, "vendor/acme/money/helpers.php", "<?php\n\nfunction acme_loaded(): void {}\n");
    write(root_path, "vendor/acme/money/functions.php", "<?php\n\nfunction acme_unloaded(): void {}\n");
    write(
        root_path,
        "vendor/composer/autoload_psr4.php",
        &format!("{HEADER}    'Acme\\\\' => array($vendorDir . '/acme/money/src'),\n);\n"),
    );
    write(
        root_path,
        "vendor/composer/autoload_files.php",
        &format!("{HEADER}    'f1' => $vendorDir . '/acme/money/helpers.php',\n);\n"),
    );

    root
}

fn orchestrator<'cfg>() -> Orchestrator<'cfg> {
    Orchestrator::new(OrchestratorConfiguration {
        php_version: PHPVersion::PHP85,
        paths: vec!["src".to_owned()],
        includes: vec!["vendor".to_owned()],
        patches: vec![],
        excludes: vec![],
        extensions: vec!["php", "sharp"],
        glob: GlobSettings::default(),
        parser_settings: ParserSettings::default(),
        analyzer_settings: AnalyzerSettings::new(PHPVersion::PHP85),
        linter_settings: LinterSettings::default(),
        guard_settings: GuardSettings::default(),
        formatter_settings: FormatSettings::default(),
        disable_default_analyzer_plugins: false,
        analyzer_plugins: vec![],
        use_progress_bars: false,
        use_colors: false,
    })
}

/// The names of `files` in the package `acme`'s folders, in order.
fn vendor_names(files: impl IntoIterator<Item = Arc<File>>) -> Vec<String> {
    let mut names: Vec<String> = files
        .into_iter()
        .map(|file| String::from_utf8_lossy(&file.name).into_owned())
        .filter(|name| name.starts_with("vendor/acme"))
        .collect();
    names.sort();
    names
}

/// The database of `root` as `mago analyze` loads it, and a service that analyzes it with Composer's maps.
fn service(root: &Path) -> (ReadDatabase, IncrementalAnalysisService) {
    let mut orchestrator = orchestrator();
    orchestrator.autoload_vendor(root).unwrap();
    let database = orchestrator.load_database(root, true, None, None).unwrap();
    let service = IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        AnalyzerSettings::new(PHPVersion::PHP85),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    )
    .with_autoloader(orchestrator.autoloader());

    (database.read_only(), service)
}

/// Each issue's code and message, in order.
fn issues(issues: &IssueCollection) -> Vec<String> {
    let mut issues: Vec<String> = issues
        .iter()
        .map(|issue| format!("{} {}", issue.code.clone().unwrap_or_default(), issue.message))
        .collect();
    issues.sort();
    issues
}

/// The names of the vendor files the database of `root` holds and the analysis of it read, and its issues.
fn analyzed(root: &Path) -> (Vec<String>, Vec<String>, Vec<String>) {
    let (database, mut service) = service(root);
    let found = issues(&service.analyze().unwrap().issues);

    (vendor_names(database.files()), vendor_names(service.autoloaded().to_vec()), found)
}

#[test]
fn a_run_reads_the_vendor_class_its_code_reaches_and_the_parent_of_that_class_and_no_other() {
    let root = project();

    let (loaded, read, issues) = analyzed(root.path());

    assert!(loaded.is_empty(), "the database reads no plain PHP vendor file: {loaded:?}");
    assert_eq!(
        read,
        ["vendor/acme/money/helpers.php", "vendor/acme/money/src/Amount.php", "vendor/acme/money/src/Money.php"]
    );
    assert!(!issues.iter().any(|issue| issue.starts_with("non-existent-class")), "{issues:?}");
    assert!(!issues.iter().any(|issue| issue.starts_with("non-existent-method")), "{issues:?}");
}

#[test]
fn the_maps_serve_a_plain_php_file_inside_a_served_folder_and_no_other() {
    let root = project();
    let mut orchestrator = orchestrator();
    orchestrator.autoload_vendor(root.path()).unwrap();
    let autoloader = orchestrator.autoloader().unwrap();
    let vendor = autoloader.vendor();

    assert!(autoloader.serves(&vendor.join("acme/money/src/Money.php")));
    assert!(!autoloader.serves(&vendor.join("acmeco/money/src/Money.php")));
    assert!(!autoloader.serves(&vendor.join("acme/money/src/Money.sharp")));
}

#[test]
fn a_vendor_function_composer_does_not_load_up_front_is_unknown() {
    let root = project();

    let (_, _, issues) = analyzed(root.path());

    assert_eq!(issues.iter().filter(|issue| issue.starts_with("non-existent-function")).count(), 1, "{issues:?}");
}

#[test]
fn a_vendor_folder_without_composers_maps_is_read_whole() {
    let root = project();
    std::fs::remove_file(root.path().join("vendor/composer/autoload_psr4.php")).unwrap();

    let (loaded, read, _) = analyzed(root.path());

    assert_eq!(loaded.len(), 5, "{loaded:?}");
    assert!(read.is_empty(), "{read:?}");
}

#[test]
fn a_vendor_sharp_file_reaches_the_class_its_extern_line_names() {
    let root = project();
    write(
        root.path(),
        "vendor/acme/money/src/Clock.php",
        "<?php\n\nnamespace Acme;\n\nfinal class Clock {\n    public function now(): int { return 1; }\n}\n",
    );
    write(
        root.path(),
        "vendor/acme/effects/Clocks.sharp",
        "namespace Acme.Effects;\n\nimport Acme.Clock;\n\nextern Clock.now uses none;\n",
    );

    let (loaded, read, issues) = analyzed(root.path());

    assert_eq!(loaded, ["vendor/acme/effects/Clocks.sharp"]);
    assert!(read.contains(&"vendor/acme/money/src/Clock.php".to_owned()), "{read:?} {issues:?}");
    assert!(issues.iter().all(|issue| !issue.contains("Clock")), "{issues:?}");
}

#[test]
fn a_vendor_package_lists_its_sharp_files_only_when_it_is_or_requires_the_standard_library() {
    let root = project();
    for package in ["heyjordanparker/php-sharp-composer", "acme/orders", "acme/legacy"] {
        write(root.path(), &format!("vendor/{package}/src/Shared.sharp"), "namespace Acme;\n");
        write(root.path(), &format!("vendor/{package}/composer.json"), &format!(r#"{{"name": "{package}"}}"#));
    }
    write(
        root.path(),
        "vendor/composer/installed.json",
        r#"{"packages": [
            {"name": "heyjordanparker/php-sharp-composer", "require": {}, "install-path": "../heyjordanparker/php-sharp-composer"},
            {"name": "acme/orders", "require": {"heyjordanparker/php-sharp-composer": "^0.9"}, "install-path": "../acme/orders"},
            {"name": "acme/legacy", "require": {"php": "^8.4"}, "install-path": "../acme/legacy"}
        ]}"#,
    );
    let mut orchestrator = orchestrator();
    orchestrator.autoload_vendor(root.path()).unwrap();

    let database = orchestrator.load_database(root.path(), true, None, None).unwrap();

    let mut sharp: Vec<String> = database
        .files()
        .map(|file| String::from_utf8_lossy(&file.name).into_owned())
        .filter(|name| Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("sharp")))
        .collect();
    sharp.sort();
    assert_eq!(
        sharp,
        ["vendor/acme/orders/src/Shared.sharp", "vendor/heyjordanparker/php-sharp-composer/src/Shared.sharp"]
    );
}

#[test]
fn a_standard_library_file_the_autoloader_reads_is_the_file_the_loader_lists() {
    let root = project();
    let library = "vendor/heyjordanparker/php-sharp-composer";
    write(root.path(), &format!("{library}/composer.json"), r#"{"name": "heyjordanparker/php-sharp-composer"}"#);
    write(
        root.path(),
        &format!("{library}/library/Sharp/Result.sharp"),
        "namespace Sharp;\n\npublic class Result {}\n",
    );
    write(
        root.path(),
        "vendor/composer/installed.json",
        r#"{"packages": [{"name": "heyjordanparker/php-sharp-composer", "require": {}, "install-path": "../heyjordanparker/php-sharp-composer"}]}"#,
    );
    write(
        root.path(),
        "vendor/composer/autoload_psr4.php",
        &format!(
            "{HEADER}    'Acme\\\\' => array($vendorDir . '/acme/money/src'),\n    'Sharp\\\\' => array($vendorDir . '/heyjordanparker/php-sharp-composer/library/Sharp'),\n);\n"
        ),
    );
    let mut orchestrator = orchestrator();
    orchestrator.autoload_vendor(root.path()).unwrap();
    let database = orchestrator.load_database(root.path(), true, None, None).unwrap();
    let listed: Vec<_> = database
        .files()
        .filter(|file| file.name.ends_with(b"library/Sharp/Result.sharp"))
        .map(|file| file.id)
        .collect();

    let read =
        orchestrator.autoloader().unwrap().load(b"Sharp\\Result", &CanonicalFolders::default(), |_| None).unwrap();

    assert_eq!(read.as_ref().map(|file| (file.is_standard_library, file.id)), listed.first().map(|id| (true, *id)));
}

#[test]
fn a_run_from_scratch_after_an_update_reads_the_vendor_files_a_cold_run_reads() {
    let root = project();
    let (database, mut warm) = service(root.path());
    warm.analyze().unwrap();

    warm.update_database(database);
    let again = issues(&warm.analyze().unwrap().issues);

    let (_, read, cold) = analyzed(root.path());
    assert_eq!(vendor_names(warm.autoloaded().to_vec()), read);
    assert_eq!(again, cold);
}

#[test]
fn an_edit_that_reaches_a_vendor_class_the_last_run_did_not_read_reads_it() {
    let root = project();
    let (_, mut warm) = service(root.path());
    warm.analyze().unwrap();
    write(
        root.path(),
        "src/Ledger.php",
        "<?php\n\nnamespace App;\n\nfunction ledger(\\Acme\\Ledger $ledger): int {\n    return $ledger->total();\n}\n",
    );

    let (database, _) = service(root.path());
    warm.update_database(database);
    let after = issues(&warm.analyze_incremental(None).unwrap().issues);

    assert!(vendor_names(warm.autoloaded().to_vec()).contains(&"vendor/acme/money/src/Ledger.php".to_owned()));
    assert_eq!(warm.analyzed_files, HashSet::from_iter([FileId::new(b"src/Ledger.php")]));
    assert!(after.iter().any(|issue| issue.starts_with("non-existent-method")), "{after:?}");
    assert_eq!(after, analyzed(root.path()).2);
}

/// `Amount` with `cents()` renamed, so `src/Shop.php`'s call of it reaches no method.
const RENAMED: &str =
    "<?php\n\nnamespace Acme;\n\nclass Amount {\n    public function amount(): int { return 1; }\n}\n";

/// The time now on `root`'s filesystem, as `Record::start` takes a compile's marker from a file it writes there.
fn marker(root: &Path) -> i64 {
    let path = root.join("marker");
    std::fs::write(&path, b"").unwrap();
    Status::of(&path, &std::fs::metadata(&path).unwrap(), &mut Filesystems::default()).1
}

/// Whether the file `name` of `root` is not older than `marker`, so a restore can't prove it unchanged and reads it
/// again, as git re-checks a racily clean entry. Taken right after [`marker`], before any later write.
fn is_tied(root: &Path, name: &str, marker: i64) -> bool {
    let path = root.join(name);
    let status = Status::of(&path, &std::fs::metadata(&path).unwrap(), &mut Filesystems::default());

    !status.is_older_than(marker)
}

/// How many of the files [`READ`] names are not older than `marker`.
fn tied(root: &Path, marker: i64) -> usize {
    READ.iter().filter(|name| is_tied(root, name, marker)).count()
}

/// A service of `root` that restores `tree` from `objects`, and how many vendor files its restore read the bytes of.
fn restored(
    root: &Path,
    objects: &mago_objects::Objects,
    tree: mago_objects::ObjectId,
) -> (IncrementalAnalysisService, usize) {
    let mut orchestrator = orchestrator();
    orchestrator.autoload_vendor(root).unwrap();
    let autoloader = orchestrator.autoloader().unwrap();
    let database = orchestrator.load_database(root, true, None, None).unwrap();
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        AnalyzerSettings::new(PHPVersion::PHP85),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    )
    .with_autoloader(Some(Arc::clone(&autoloader)));
    let restored = service.restore(objects, tree, b"key", None, &CanonicalFolders::default()).unwrap();
    assert!(restored, "the state restores");

    (service, autoloader.reads())
}

#[test]
fn a_restore_reads_no_unchanged_vendor_file() {
    let root = project();
    let marker = marker(root.path());
    let tied = tied(root.path(), marker);
    let amount_tied = is_tied(root.path(), READ[0], marker);
    let (_, mut first) = service(root.path());
    first.analyze().unwrap();
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let tree = first.persist(b"key", marker, &objects).unwrap().unwrap();

    let (_, unchanged) = restored(root.path(), &objects, tree);
    write(root.path(), "vendor/acme/money/src/Amount.php", RENAMED);
    let (mut edited, read) = restored(root.path(), &objects, tree);
    let after = issues(&edited.analyze_incremental(None).unwrap().issues);

    assert_eq!(unchanged, tied, "a restore read vendor files other than those not older than the marker");
    assert_eq!(read, tied + usize::from(!amount_tied), "a restore read other vendor files than the edited one");
    assert!(after.iter().any(|issue| issue.starts_with("non-existent-method")), "{after:?}");
    assert_eq!(after, analyzed(root.path()).2);
}

/// `Amount.php` is written after the analysis read it and before the analysis is stored.
#[test]
fn a_vendor_file_written_after_its_read_is_read_again() {
    let root = project();
    let marker = marker(root.path());
    let tied = tied(root.path(), marker);
    let amount_tied = is_tied(root.path(), READ[0], marker);
    let (_, mut first) = service(root.path());
    first.analyze().unwrap();
    write(root.path(), "vendor/acme/money/src/Amount.php", RENAMED);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let tree = first.persist(b"key", marker, &objects).unwrap().unwrap();

    let (mut later, read) = restored(root.path(), &objects, tree);
    let after = issues(&later.analyze_incremental(None).unwrap().issues);

    assert_eq!(read, tied + usize::from(!amount_tied), "a restore read other vendor files than the rewritten one");
    assert!(after.iter().any(|issue| issue.starts_with("non-existent-method")), "{after:?}");
    assert_eq!(after, analyzed(root.path()).2);
}

/// The project moves to another folder after its analysis is stored.
#[test]
fn a_restore_in_a_moved_project_reads_the_vendor_files_served_there() {
    let root = project();
    let marker = marker(root.path());
    let (_, mut first) = service(root.path());
    first.analyze().unwrap();
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let tree = first.persist(b"key", marker, &objects).unwrap().unwrap();
    let moved = tempfile::tempdir().unwrap();
    std::fs::rename(root.path(), moved.path()).unwrap();

    let (service, _) = restored(moved.path(), &objects, tree);

    let served = moved.path().canonicalize().unwrap();
    assert!(!service.autoloaded().is_empty());
    assert!(
        service.autoloaded().iter().all(|file| file.path.as_deref().is_some_and(|path| path.starts_with(&served)))
    );
}
