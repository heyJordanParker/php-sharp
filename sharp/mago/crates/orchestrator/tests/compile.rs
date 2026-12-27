#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::little_endian_bytes)]

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::shared::Shared;
use mago_codex::reference::SymbolReferences;
use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_orchestrator::error::OrchestratorError;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_orchestrator::service::incremental_analysis::Part;
use mago_orchestrator::service::incremental_analysis::codex::LibraryCodex;
use mago_orchestrator::service::incremental_analysis::compile::Compilation as Outcome;
use mago_orchestrator::service::incremental_analysis::compile::CompiledFiles;
use mago_orchestrator::service::incremental_analysis::compile::Folder;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_sharp_bridge::unit;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_bridge::unit::source_hash;
use mago_sharp_lean::Reach;
use mago_sharp_lean::Translation;
use mago_sharp_lean::refusals;
use mago_word::word;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use std::sync::LazyLock;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::FolderNamespace;
use mago_prelude::Prelude;
use mago_sharp_bridge::unit::header;
use mago_sharp_bridge::unit::sharp_unit_header;
use mago_syntax::settings::ParserSettings;

use crate::PRELUDE;

static PLUGIN_REGISTRY: LazyLock<Arc<PluginRegistry>> =
    LazyLock::new(|| Arc::new(PluginRegistry::with_library_providers()));

/// The build ID of the checker the tests compile with.
const CHECKER: [u8; 16] = *b"the checker's id";

fn prelude() -> (CodebaseMetadata, SymbolReferences) {
    let Prelude { metadata, symbol_references, .. } = PRELUDE.clone();

    (metadata, symbol_references)
}

/// The standard library's `Sharp\System\Environment`, the abstract effect class of the effect `Environment`, at
/// the library's path, with its `currentDirectory`.
const ENVIRONMENT: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/System/Environment.sharp",
    "namespace Sharp.System;\n\npublic effect abstract class Environment\n{\n    public abstract string currentDirectory();\n}\n",
);

/// A project of files, each a workspace-relative name and its contents. A PHP file under `vendor/` is vendored, and
/// every other file is a host file, as `mago compile` loads every `.sharp` file. A file under the standard
/// library's package is the library's, as the loader marks it from the package's `composer.json`, and a file under
/// `tests/` is a test file, as the loader marks a file of a folder `composer.json` lists under `autoload-dev`.
fn project(files: &[(&str, &str)]) -> Database<'static> {
    let mut database = Database::new(DatabaseConfiguration::new(Path::new("/project"), vec![], vec![], vec![], vec![]));
    for (name, contents) in files {
        let file_type =
            if name.starts_with("vendor/") && Path::new(name).extension().is_some_and(|extension| extension == "php") {
                FileType::Vendored
            } else {
                FileType::Host
            };
        let mut file = File::new(
            Cow::Owned(name.as_bytes().to_vec()),
            file_type,
            Some(Path::new("/project").join(name)),
            Cow::Owned(contents.as_bytes().to_vec()),
        );
        file.is_standard_library = name.starts_with("vendor/heyjordanparker/php-sharp-composer/");
        if name.starts_with("tests/") {
            file.folder_namespace = Some(FolderNamespace::Test);
        }
        database.add(file);
    }

    database
}

/// The service after a full analysis of `database`.
fn analyzed(database: &Database<'static>) -> IncrementalAnalysisService {
    analyzed_with(database, Settings::default())
}

/// The service after a full analysis of `database` that kept what it gave the lowering of each PHP# file.
fn analyzed_for_lowering(database: &Database<'static>) -> IncrementalAnalysisService {
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        prelude,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work()
    .keeping_lowering_inputs();
    service.analyze().expect("the analysis runs");

    service
}

/// The name of each file the compiles of `service` analyzed again to lower it.
fn analyzed_to_lower(service: &IncrementalAnalysisService) -> BTreeSet<String> {
    service
        .work()
        .analyzed_to_lower
        .iter()
        .map(|file_id| String::from_utf8_lossy(&service.database().get(file_id).expect("the file exists").name).into())
        .collect()
}

/// The name of each file the compiles of `service` built the input paths of after the first `after` it built.
fn inputs_built(service: &IncrementalAnalysisService, after: usize) -> BTreeSet<String> {
    service.work().inputs_built[after..]
        .iter()
        .map(|file_id| String::from_utf8_lossy(&service.database().get(file_id).expect("the file exists").name).into())
        .collect()
}

/// The service after a full analysis of `database` under `settings`.
fn analyzed_with(database: &Database<'static>, settings: Settings) -> IncrementalAnalysisService {
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        prelude,
        settings,
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work();
    service.analyze().expect("the analysis runs");

    service
}

/// Stamps every input as an empty file, so a test sees which inputs a file has.
fn empty_stamp(path: &[u8]) -> Result<Option<Input>, DatabaseError> {
    Ok(Some(absent(path)))
}

/// The input of `path` stamped absent, as one no file is at.
fn absent(path: &[u8]) -> Input {
    Input { path: path.to_vec(), size: 0, mtime_ns: 0, hash: [0; 16], declarations_hash: [0; 16] }
}

/// Stamps each file of `database` with its size and hash, and `composer.lock` as an empty file.
fn database_stamp(database: &Database<'static>) -> impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync {
    let database = database.read_only();

    move |path| {
        if path == b"composer.lock" {
            return empty_stamp(path);
        }

        Ok(database.get(&FileId::new(path)).ok().map(|file| Input {
            path: path.to_vec(),
            size: u64::from(file.size),
            mtime_ns: 0,
            hash: file.source_hash(),
            declarations_hash: [0; 16],
        }))
    }
}

/// Proves every law, as a Lean step that refuses nothing.
fn proved(
    _: Vec<Arc<Translation>>,
    _: &Reach,
    _: &HashSet<FileId>,
) -> std::io::Result<HashMap<FileId, IssueCollection>> {
    Ok(HashMap::default())
}

/// No compiled file, as a compile with no `.sharp` folder finds.
fn uncompiled(_: &File) -> Result<Option<Vec<u8>>, DatabaseError> {
    Ok(None)
}

/// The bytes of an accepted file's compiled file, which a compile into no folder gives back as they are, and the stamp of
/// each input it names, as the compile's generation lists them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Made {
    code: Vec<u8>,
    inputs: Vec<Input>,
}

/// The bytes of `made`: its compiled file's, then those of the generation's inputs list that stamps its inputs.
fn made_bytes(made: &Made) -> Vec<u8> {
    [made.code.as_slice(), &unit::generation_inputs(Vec::new(), made.inputs.clone(), [0; 16], &Library::default())]
        .concat()
}

/// The stamp each input the compiled file `code` names has among `rows`, the inputs a compile's generation lists.
fn stamps_in(rows: &[Input], code: &[u8]) -> Vec<Input> {
    unit::input_paths(code)
        .expect("a compiled file this bridge reads")
        .into_iter()
        .map(|named| {
            rows.iter()
                .find(|row| row.path == named.path && (row.declarations_hash != [0; 16]) == named.by_declarations)
                .expect("the generation lists each input a compiled file names")
                .clone()
        })
        .collect()
}

/// `compilations` with the stamp of each accepted file's inputs, from `files`, the record the compile that made them kept.
fn stamped(compilations: Vec<(FileId, Compilation)>, files: &CompiledFiles) -> Vec<(FileId, Compilation)> {
    let rows = files.inputs();

    compilations
        .into_iter()
        .map(|(file_id, compilation)| match compilation {
            Compilation::Accepted(made) => {
                let inputs = stamps_in(&rows, &made.code);
                (file_id, Compilation::Accepted(Made { inputs, ..made }))
            }
            compilation => (file_id, compilation),
        })
        .collect()
}

/// What a compile of these tests makes of a file.
type Compilation = Outcome<Made>;

fn unwritten(_: &File, code: Vec<u8>) -> Made {
    Made { code, inputs: Vec::new() }
}

/// Each compilation of a compile of `service` that keeps no file, as the first compile of a project runs.
fn fresh(
    service: &mut IncrementalAnalysisService,
    stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
    check: impl FnOnce(Vec<Arc<Translation>>, &Reach, &HashSet<FileId>) -> std::io::Result<HashMap<FileId, IssueCollection>>,
    standard_library: &Library,
    refusing: impl FnOnce(IssueCollection) -> IssueCollection,
) -> Result<Vec<(FileId, Compilation)>, OrchestratorError> {
    let folder =
        Folder { last: CompiledFiles::default(), compiled: &uncompiled, intact: &mut |_| false, write: &unwritten };

    service.compile(folder, stamp, check, standard_library, refusing).map(|(compiled, files)| stamped(compiled, &files))
}

/// Each compiled file of `service` by its name.
fn compile(
    service: &mut IncrementalAnalysisService,
    stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
) -> std::collections::BTreeMap<String, Compilation> {
    compile_refusing(service, stamp, |issues| issues)
}

/// [`compile`], where the errors `refusing` keeps refuse their files, as the hosts' compile keeps none of them.
fn compile_refusing(
    service: &mut IncrementalAnalysisService,
    stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
    refusing: impl FnOnce(IssueCollection) -> IssueCollection,
) -> std::collections::BTreeMap<String, Compilation> {
    let compiled = fresh(service, stamp, proved, &Library::default(), refusing).expect("the compile runs");
    let database = service.database();

    compiled
        .into_iter()
        .map(|(file_id, compilation)| {
            (
                String::from_utf8_lossy(&database.get(&file_id).expect("a compiled file exists").name).into_owned(),
                compilation,
            )
        })
        .collect()
}

/// The `.sharpc` bytes of the accepted file `name`.
fn accepted<'compiled>(
    compiled: &'compiled std::collections::BTreeMap<String, Compilation>,
    name: &str,
) -> &'compiled [u8] {
    match compiled.get(name) {
        Some(Compilation::Accepted(made)) => &made.code,
        other => panic!("{name} is not accepted: {other:?}"),
    }
}

/// The stamp of each input the accepted file `name` names.
fn accepted_inputs<'compiled>(
    compiled: &'compiled std::collections::BTreeMap<String, Compilation>,
    name: &str,
) -> &'compiled [Input] {
    match compiled.get(name) {
        Some(Compilation::Accepted(made)) => &made.inputs,
        other => panic!("{name} is not accepted: {other:?}"),
    }
}

fn compiled_key(bytes: &[u8]) -> [u8; 16] {
    header(bytes).expect("the header is valid").key
}

/// Each input stamp of `stamps`.
fn inputs(stamps: &[Input]) -> Vec<Input> {
    stamps.to_vec()
}

fn input_paths(stamps: &[Input]) -> Vec<String> {
    stamps.iter().map(|input| String::from_utf8_lossy(&input.path).into_owned()).collect()
}

fn messages(issues: &IssueCollection) -> Vec<String> {
    let mut messages: Vec<String> = issues.iter().map(|issue| issue.message.clone()).collect();
    messages.sort_unstable();
    messages
}

const ORDER: &str = "namespace App;\n\npublic class Order\n{\n    public int total(int extra)\n    {\n        return extra + 1;\n    }\n}\n";

/// A compiled file names no checker build, so a compile by another build of a tree whose code no change reached
/// writes each file's compiled bytes as the last build wrote them, and an upgrade writes no compiled file again.
#[test]
fn an_upgrade_that_changes_no_compiled_code_compiles_the_same_bytes() {
    let database = project(&[("app/Order.sharp", ORDER)]);
    let mut service = analyzed(&database);
    let library = Library { native_fingerprint: [0x2d; 16], version: b"0.3.2".to_vec() };
    let mut compile = || {
        let folder =
            Folder { last: CompiledFiles::default(), compiled: &uncompiled, intact: &mut |_| false, write: &unwritten };

        service
            .compile(folder, empty_stamp, proved, &library, |issues| issues)
            .map(|(compiled, _)| compiled)
            .expect("the compile runs")
            .into_iter()
            .map(|(file_id, compilation)| match compilation {
                Compilation::Accepted(made) => (file_id, made),
                _ => panic!("{file_id:?} is not accepted"),
            })
            .collect::<Vec<_>>()
    };

    let before = compile();
    let after = compile();

    assert_eq!(before.len(), 1);
    assert_eq!(after, before);
}

#[test]
fn an_accepted_file_compiles_to_bytes_whose_header_names_its_source() {
    let database = project(&[("app/Order.sharp", ORDER)]);
    let mut service = analyzed(&database);
    let library = Library { native_fingerprint: [0x2d; 16], version: b"0.3.2".to_vec() };

    let compiled = fresh(&mut service, empty_stamp, proved, &library, |issues| issues).expect("the compile runs");

    assert_eq!(compiled.len(), 1, "{compiled:?}");
    let (file_id, Compilation::Accepted(made)) = &compiled[0] else {
        panic!("app/Order.sharp is refused: {compiled:?}");
    };
    assert_eq!(*file_id, FileId::new(b"app/Order.sharp"));
    let header = header(&made.code).expect("the header is valid");
    assert_eq!(header.source_hash, source_hash(ORDER.as_bytes()));
    assert_eq!(header.source_size, ORDER.len() as u64);
}

#[test]
fn a_file_with_a_type_error_is_refused_with_its_errors_and_a_php_file_gets_no_compiled_file() {
    let broken =
        "namespace App;\n\npublic class Broken\n{\n    public int total()\n    {\n        return \"one\";\n    }\n}\n";
    let database = project(&[
        ("app/Order.sharp", ORDER),
        ("app/Broken.sharp", broken),
        ("lib/Legacy.php", "<?php\n\nnamespace Lib;\n\nfinal class Legacy {}\n"),
    ]);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    assert_eq!(compiled.keys().collect::<Vec<_>>(), ["app/Broken.sharp", "app/Order.sharp"]);
    accepted(&compiled, "app/Order.sharp");
    let Some(Compilation::Refused(errors)) = compiled.get("app/Broken.sharp") else {
        panic!("app/Broken.sharp is not refused: {compiled:?}");
    };
    assert!(!errors.is_empty());
    assert!(errors.iter().all(|issue| issue.level == Level::Error), "{errors:?}");
}

/// Spec section 27: the hosts' compile, whose errors refuse no file, lowers code with errors as written, as `tsc`
/// emits despite type errors, so a host still loads the project while it has type errors. Each of `files` holds an
/// error, so the compile whose errors refuse their files refuses each, and the hosts' compile accepts each, beside
/// `app/Order.sharp`, which some of them call.
fn assert_lowered_despite_errors(files: &[(&str, &str)]) {
    let database = project(&files.iter().copied().chain([("app/Order.sharp", ORDER)]).collect::<Vec<_>>());
    let mut service = analyzed(&database);

    let refused = compile(&mut service, empty_stamp);
    let lowered = compile_refusing(&mut service, empty_stamp, |_| IssueCollection::default());

    let unrefused: Vec<&str> = files
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !matches!(refused.get(*name), Some(Compilation::Refused(_))))
        .collect();
    let unlowered: Vec<(&str, Option<&Compilation>)> = files
        .iter()
        .map(|(name, _)| (*name, lowered.get(*name)))
        .filter(|(_, compilation)| !matches!(compilation, Some(Compilation::Accepted(_))))
        .collect();
    assert!(unrefused.is_empty(), "these hold no error: {unrefused:?}");
    assert!(unlowered.is_empty(), "the hosts' compile doesn't lower these: {unlowered:#?}");
}

/// A `Map` spread into a `List` literal is the error `invalid-array-element`, which refuses its file. The hosts'
/// compile lowers it as the `List` literal written, `[...$counts, 'soup']`, PHP's runtime spread, where its lowering
/// panicked with "the checker refuses a `List` element in a `Map` literal".
#[test]
fn a_map_spread_into_a_list_literal_lowers_as_written_despite_its_error() {
    let menu = "namespace App;\n\npublic class Menu\n{\n    public List<int|string> names(Map<string, int> counts)\n    {\n        return [...counts, \"soup\"];\n    }\n}\n";
    let database = project(&[("app/Menu.sharp", menu)]);
    let mut service = analyzed(&database);

    let refused = compile(&mut service, empty_stamp);

    let Some(Compilation::Refused(errors)) = refused.get("app/Menu.sharp") else {
        panic!("app/Menu.sharp is not refused: {refused:?}");
    };
    assert!(errors.iter().any(|issue| issue.code.as_deref() == Some("invalid-array-element")), "{errors:?}");
    assert_lowered_despite_errors(&[("app/Menu.sharp", menu)]);
}

/// A literal of values and entries is no `List` and no `Map`, and lowers as the PHP array literal written, where its
/// lowering panicked with "the checker refuses a `List` element in a `Map` literal" and "the checker refuses a `Map`
/// entry in a `List` literal".
#[test]
fn a_literal_of_values_and_entries_lowers_as_written_despite_its_error() {
    assert_lowered_despite_errors(&[
        ("app/Keyed.sharp", "namespace App;\n\npublic class Keyed\n{\n    public List<int> a() => [\"a\": 1, 2];\n}\n"),
        (
            "app/Listed.sharp",
            "namespace App;\n\npublic class Listed\n{\n    public List<int> a() => [1, \"a\": 2];\n}\n",
        ),
        (
            "app/Mapped.sharp",
            "namespace App;\n\npublic class Mapped\n{\n    public Map<string, int> a() => [\"a\": 1, 2];\n}\n",
        ),
    ]);
}

/// A call the analysis resolves to nothing, of a method no class declares, lowers as the PHP call written, where its
/// lowering panicked with "the analysis records what each call of a file the checker accepted runs".
#[test]
fn a_call_the_analysis_resolves_to_nothing_lowers_as_written_despite_its_error() {
    assert_lowered_despite_errors(&[
        (
            "app/Missing.sharp",
            "namespace App;\n\npublic class Missing\n{\n    public int a() => this.nope(1 + 2);\n}\n",
        ),
        (
            "app/Lambda.sharp",
            "namespace App;\n\npublic class Lambda\n{\n    public int a() => this.nope(x => x + 1);\n}\n",
        ),
        (
            "app/Unbound.sharp",
            "namespace App;\n\npublic class Unbound\n{\n    public int a() => Order.nope(1 + 2);\n}\n",
        ),
    ]);
}

/// The arguments of a call on a class no file declares, or on the parent of a class with none, are analyzed as
/// any call's are, so they lower as written beside the call. The call's lowering panicked as any call's the
/// analysis resolves to nothing did, and its arguments' then panicked with "the analysis types every expression of
/// a file the checker accepted".
#[test]
fn the_arguments_of_a_call_on_an_unknown_class_lower_as_written_despite_its_error() {
    assert_lowered_despite_errors(&[
        ("app/Unknown.sharp", "namespace App;\n\npublic class Unknown\n{\n    public int a() => Nope.run(1 + 2);\n}\n"),
        (
            "app/Passed.sharp",
            "namespace App;\n\npublic class Passed\n{\n    public int a() => Nope.run(x => x + 1);\n}\n",
        ),
        (
            "app/Orphan.sharp",
            "namespace App;\n\npublic class Orphan\n{\n    public int a() => parent.nope(1 + 2);\n}\n",
        ),
    ]);
}

/// A read or a write of a member no class declares lowers as written, a property of that name, or a constant read
/// through a class, where its lowering panicked with "the checker refuses `App\Read.missing`, which names no
/// member" and "a class's member read names a static member".
#[test]
fn a_member_no_class_declares_lowers_as_written_despite_its_error() {
    assert_lowered_despite_errors(&[
        ("app/Read.sharp", "namespace App;\n\npublic class Read\n{\n    public int a() => this.missing + 1;\n}\n"),
        (
            "app/Written.sharp",
            "namespace App;\n\npublic class Written\n{\n    public void a() { this.missing = 1 + 2; }\n}\n",
        ),
        (
            "app/Nested.sharp",
            "namespace App;\n\npublic class Nested\n{\n    public int a() => Nope.Inner.run(1 + 2);\n}\n",
        ),
        (
            "app/Caught.sharp",
            "namespace App;\n\npublic class Caught\n{\n    public int a() { try { return 1; } catch (Nope e) { return e.code; } }\n}\n",
        ),
    ]);
}

/// A class no file declares, as a parameter's type or in a class-like's header, lowers as its name written, which
/// PHP finds no class of when it runs, where its lowering panicked with "the analyzer refuses a type PHP# can't
/// write" and "the checker refuses the unknown class `App\Nope`".
#[test]
fn an_unknown_class_lowers_as_its_name_despite_its_error() {
    assert_lowered_despite_errors(&[
        ("app/Typed.sharp", "namespace App;\n\npublic class Typed\n{\n    public int a(T v) => v.run();\n}\n"),
        ("app/Child.sharp", "namespace App;\n\npublic class Child : Nope\n{\n}\n"),
        ("app/Both.sharp", "namespace App;\n\npublic class Both : Order, Nope\n{\n}\n"),
        ("app/Shaped.sharp", "namespace App;\n\npublic struct Shaped : Nope\n{\n}\n"),
        ("app/Contract.sharp", "namespace App;\n\npublic interface Contract : Nope\n{\n}\n"),
    ]);
}

/// The errors that refuse `source`, as `app/Shape.sharp`, in the hosts' compile, each as `code: message`.
fn refused_for_the_hosts(source: &str) -> Vec<String> {
    let database = project(&[("app/Shape.sharp", source)]);
    let mut service = analyzed(&database);

    let compiled = compile_refusing(&mut service, empty_stamp, |_| IssueCollection::default());

    let Some(Compilation::Refused(errors)) = compiled.get("app/Shape.sharp") else {
        panic!("app/Shape.sharp is not refused: {compiled:?}");
    };
    errors.iter().map(|issue| format!("{}: {}", issue.code.as_deref().unwrap_or("none"), issue.message)).collect()
}

/// Spec section 27: a file whose code isn't PHP# doesn't lower, so the hosts' compile refuses it by its language
/// errors alone, as a missing element in a `List` literal, which the lowering panicked on.
#[test]
fn a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts() {
    assert_eq!(
        refused_for_the_hosts("namespace App;\n\npublic class Shape\n{\n    public List<int> a() => [1, , 2];\n}\n"),
        ["parse: Unexpected `,`"]
    );
}

/// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: `static`, which PHP#
/// doesn't write, as a call's receiver.
#[test]
fn a_call_on_static_is_refused_by_its_parse_error_for_the_hosts() {
    assert_eq!(
        refused_for_the_hosts(
            "namespace App;\n\npublic class Shape\n{\n    public int a() => static.nope(1 + 2);\n}\n"
        ),
        ["parse: Unexpected `static`"]
    );
}

/// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: a write to a name that
/// names no local, which the semantic checks refuse.
#[test]
fn a_write_to_a_constant_is_refused_by_its_semantics_error_for_the_hosts() {
    assert_eq!(
        refused_for_the_hosts("namespace App;\n\npublic class Shape\n{\n    public void a() { nope = 1 + 2; }\n}\n"),
        ["semantics: `nope` can't be written to."]
    );
}

/// As [`a_missing_element_in_a_list_literal_is_refused_by_its_parse_error_for_the_hosts`]: a type parameter in a
/// class's header, where its lowering panicked with "the checker refuses the unknown class `T`".
#[test]
fn a_type_parameter_in_a_header_is_refused_by_its_semantics_error_for_the_hosts() {
    assert_eq!(
        refused_for_the_hosts("namespace App;\n\npublic class Shape<T> : T\n{\n}\n"),
        [
            "semantics: A header names classes and interfaces, and `T` is neither: list a class or an interface, as in `: DatabaseEntity, Linkable`."
        ]
    );
}

/// Spec section 7: the analysis reads no statement after one that ends its block, so it types none of their
/// expressions, and the hosts' compile refuses the file by its `unevaluated-code` error, as it refuses a file that
/// doesn't parse, where the lowering of the comparison after the `return` panicked on its untyped call.
#[test]
fn a_statement_that_never_runs_is_refused_by_its_unevaluated_code_error_for_the_hosts() {
    assert_eq!(
        refused_for_the_hosts(concat!(
            "namespace App;\n\npublic class Shape\n{\n    public static int count(string name) => 1;\n\n",
            "    public void each(List<int> items, Function<void(List<int>)> visit)\n    {\n        visit(items);\n    }\n\n",
            "    public void run(List<int> items)\n    {\n        this.each(items, (List<int> values) => {\n",
            "            for (const value of values) {\n                return;\n",
            "                if (Shape.count(\"a\") == value) {\n                    Shape.count(\"b\");\n                }\n",
            "            }\n        });\n    }\n}\n",
        )),
        ["unevaluated-code: This statement never runs, because line 16 ends the block."]
    );
}

/// Spec section 11: a type parameter's bound is a class or an interface, so `Any?` is a refused bound, which bounds
/// nothing, and its one error is its own file's. A file that creates the class has none, and compiles.
#[test]
fn a_file_that_creates_a_class_whose_bound_is_refused_compiles_and_the_class_s_file_is_refused() {
    let boxed =
        "namespace App;\n\npublic class Box<T : Any?>\n{\n    public Box(public T item { get; })\n    {\n    }\n}\n";
    let packer = "namespace App;\n\npublic class Packer\n{\n    public Box<int> pack()\n    {\n        return new Box<int>(1);\n    }\n}\n";
    let database = project(&[("app/Box.sharp", boxed), ("app/Packer.sharp", packer)]);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    accepted(&compiled, "app/Packer.sharp");
    let Some(Compilation::Refused(errors)) = compiled.get("app/Box.sharp") else {
        panic!("app/Box.sharp is not refused: {compiled:?}");
    };
    assert!(!errors.is_empty());
}

const MONEY: &str = "namespace App;\n\npublic class Money\n{\n    public const int CENTS = 100;\n\n    public int amount()\n    {\n        return 1;\n    }\n}\n";
const ORDER_OF_MONEY: &str = "namespace App;\n\nimport Acme.Tax;\nimport Lib.Rate;\n\npublic class Order\n{\n    public int total(Money money)\n    {\n        return money.amount() + Rate.percent() + Tax.rate();\n    }\n}\n";
const CASH: &str = "namespace App;\n\npublic class Cash : Money\n{\n}\n";
const RATES: &str =
    "namespace App;\n\npublic class Rates\n{\n    public int cents()\n    {\n        return Money.CENTS;\n    }\n}\n";
const UNRELATED: &str =
    "namespace App;\n\npublic class Unrelated\n{\n    public int one()\n    {\n        return 1;\n    }\n}\n";
const RATE: &str = "<?php\n\nnamespace Lib;\n\nfinal class Rate\n{\n    public static function percent(): int\n    {\n        return 5;\n    }\n}\n";
const TAX: &str = "<?php\n\nnamespace Acme;\n\nfinal class Tax\n{\n    public static function rate(): int\n    {\n        return 2;\n    }\n}\n";

/// The project the input and key tests edit.
fn shop(money: &str, rate: &str) -> Vec<(&'static str, String)> {
    vec![
        ("app/Money.sharp", money.to_string()),
        ("app/Order.sharp", ORDER_OF_MONEY.to_string()),
        ("app/Cash.sharp", CASH.to_string()),
        ("app/Rates.sharp", RATES.to_string()),
        ("app/Unrelated.sharp", UNRELATED.to_string()),
        ("lib/Rate.php", rate.to_string()),
        (
            "app/Stubs/Shop.sharp",
            "namespace App.Stubs;\n\nimport Acme.Tax;\nimport Lib.Rate;\n\nextern Rate uses none;\nextern Tax uses none;\n".to_string(),
        ),
        ("vendor/acme/tax/src/Tax.php", TAX.to_string()),
    ]
}

fn shop_project(files: &[(&'static str, String)]) -> Database<'static> {
    project(&files.iter().map(|(name, contents)| (*name, contents.as_str())).collect::<Vec<_>>())
}

#[test]
fn a_file_names_its_source_its_namespaces_module_files_and_each_file_whose_edit_reanalyzes_it() {
    let database = shop_project(&shop(MONEY, RATE));
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Order.sharp")),
        ["app/Module.sharp", "app/Money.sharp", "app/Order.sharp", "lib/Rate.php"],
        "a vendor file is left to composer.lock"
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Unrelated.sharp")),
        ["app/Module.sharp", "app/Unrelated.sharp"]
    );
}

#[test]
fn a_standard_library_file_names_its_own_source_alone() {
    let database = project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]);

    let compiled = compile(&mut analyzed(&database), empty_stamp);

    // PHP# compiles the library at its release, so its file is stale only when its own source changes.
    assert_eq!(input_paths(accepted_inputs(&compiled, TEXT_PATH)), [TEXT_PATH]);
}

#[test]
fn an_input_no_file_is_at_is_stored_absent_as_an_all_zero_stamp() {
    let database = project(&[("app/Order.sharp", ORDER)]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));

    assert_eq!(
        inputs(accepted_inputs(&compiled, "app/Order.sharp")),
        [
            absent(b"app/Module.sharp"),
            Input {
                path: b"app/Order.sharp".to_vec(),
                size: ORDER.len() as u64,
                mtime_ns: 0,
                hash: source_hash(ORDER.as_bytes()),
                declarations_hash: [0; 16],
            },
        ]
    );
}

#[test]
fn an_edit_to_a_source_changes_only_its_own_input_in_its_compiled_file() {
    let edited = ORDER_OF_MONEY.replace("Tax.rate()", "Tax.rate() + 1");
    let mut files = shop(MONEY, RATE);
    for (name, contents) in &mut files {
        if *name == "app/Order.sharp" {
            contents.clone_from(&edited);
        }
    }
    let before = shop_project(&shop(MONEY, RATE));
    let after = shop_project(&files);

    let before_compiled = compile(&mut analyzed(&before), database_stamp(&before));
    let after_compiled = compile(&mut analyzed(&after), database_stamp(&after));

    let changed: Vec<Input> = inputs(accepted_inputs(&after_compiled, "app/Order.sharp"))
        .into_iter()
        .filter(|input| !inputs(accepted_inputs(&before_compiled, "app/Order.sharp")).contains(input))
        .collect();
    assert_eq!(
        changed,
        [Input {
            path: b"app/Order.sharp".to_vec(),
            size: edited.len() as u64,
            mtime_ns: 0,
            hash: source_hash(edited.as_bytes()),
            declarations_hash: [0; 16],
        }]
    );
}

/// A PHP# file that reads `Lib\Rate` through its alias `Lib\Pace`.
const PACED: &str = "namespace App;\n\nimport Lib.Pace;\n\npublic class Paced\n{\n    public int percent()\n    {\n        return Pace.percent();\n    }\n}\n";

#[test]
fn a_file_that_declares_a_class_alias_is_an_input_of_each_file_that_reads_the_alias() {
    let mut files = shop(MONEY, RATE);
    files.push(("lib/aliases.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'Lib\\\\Pace');\n".to_string()));
    files.push(("app/Paced.sharp", PACED.to_string()));
    let database = shop_project(&files);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Paced.sharp")),
        ["app/Module.sharp", "app/Paced.sharp", "lib/Rate.php", "lib/aliases.php"]
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Unrelated.sharp")),
        ["app/Module.sharp", "app/Unrelated.sharp"]
    );
}

/// A PHP# file that names `Lib\Pace` only as a parameter type.
const FITTED: &str = "namespace App;\n\nimport Lib.Pace;\n\npublic class Fitted\n{\n    public int fits(Pace pace)\n    {\n        return 1;\n    }\n}\n";

#[test]
fn a_file_that_reads_an_alias_of_an_alias_lists_the_file_of_each_alias_and_of_the_class_it_names() {
    let mut files = shop(MONEY, RATE);
    files.push(("lib/aliases.php", "<?php\n\nclass_alias('Lib\\\\Rapid', 'Lib\\\\Pace');\n".to_string()));
    files.push(("lib/rapid.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'Lib\\\\Rapid');\n".to_string()));
    files.push(("app/Paced.sharp", PACED.to_string()));
    files.push(("app/Fitted.sharp", FITTED.to_string()));
    let database = shop_project(&files);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Paced.sharp")),
        ["app/Module.sharp", "app/Paced.sharp", "lib/Rate.php", "lib/aliases.php", "lib/rapid.php"]
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Fitted.sharp")),
        ["app/Fitted.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php", "lib/rapid.php"]
    );
}

/// A file that names `App\Pace` by its bare name in its own namespace, `App`, with no import, in a call and in a
/// parameter type, where `App\Pace` is an alias of `Lib\Rate`.
#[test]
fn a_file_that_names_an_alias_of_its_own_namespace_with_no_import_lists_the_file_of_the_alias() {
    let mut files = shop(MONEY, RATE);
    files.push(("lib/aliases.php", "<?php\n\nclass_alias(\\Lib\\Rate::class, 'App\\\\Pace');\n".to_string()));
    files.push((
        "app/Bare.sharp",
        "namespace App;\n\npublic class Bare\n{\n    public int percent()\n    {\n        return Pace.percent();\n    }\n}\n"
            .to_string(),
    ));
    files.push((
        "app/BareFit.sharp",
        "namespace App;\n\npublic class BareFit\n{\n    public int fits(Pace pace)\n    {\n        return 1;\n    }\n}\n"
            .to_string(),
    ));
    let database = shop_project(&files);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Bare.sharp")),
        ["app/Bare.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php"]
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/BareFit.sharp")),
        ["app/BareFit.sharp", "app/Module.sharp", "lib/Rate.php", "lib/aliases.php"]
    );
}

/// A library's polyfill of a function the engine builds in, as `if (!function_exists('str_starts_with'))` declares,
/// never runs beside the engine's own, so its file is no input of a file whose code calls the function, here through
/// the standard library's `startsWith`. A library's polyfill of a function with no built-in of its name, as
/// `shop_label`, declares the function, so its file is an input.
#[test]
fn a_polyfill_of_a_built_in_function_is_no_input_and_one_of_a_library_function_is() {
    let database = project(&[
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/StringMembers.sharp",
            "namespace Sharp.Text;\n\npublic static class StringMembers\n{\n    extension(string text)\n    {\n        public bool startsWith(string prefix) => global.str_starts_with(text, prefix);\n    }\n}\n",
        ),
        (
            "app/Prefix.sharp",
            "namespace App;\n\nimport Lib;\n\npublic class Prefix\n{\n    public bool starts() => \"ab\".startsWith(\"a\");\n\n    public string label() => Lib.shop_label(\"a\");\n}\n",
        ),
        (
            "app/Externs.sharp",
            "namespace App;\n\nimport Lib;\n\nextern namespace Lib for shop_label;\n\nextern Lib.shop_label uses none;\n",
        ),
        (
            "lib/polyfills.php",
            "<?php\n\nif (!function_exists('str_starts_with')) {\n    function str_starts_with($haystack, $needle) {\n        return true;\n    }\n}\n",
        ),
        (
            "lib/helpers.php",
            "<?php\n\nif (!function_exists('shop_label')) {\n    function shop_label(string $name): string {\n        return $name;\n    }\n}\n",
        ),
    ]);

    let compiled = compile(&mut analyzed(&database), empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Prefix.sharp")),
        ["app/*.sharp", "app/Externs.sharp", "app/Module.sharp", "app/Prefix.sharp", "lib/helpers.php"]
    );
}

/// A library's polyfill of a function the engine builds in never stands for the function, since the codebase keeps
/// the built-in, so an edit of the polyfill changes no caller's result: its body, its return type changed, or its
/// return type dropped, which takes the polyfill's return from its body. `mago analyze --watch` analyzes the
/// polyfill's file alone after each, and reports what a full analysis reports.
#[test]
fn an_edit_of_a_polyfill_of_a_built_in_function_analyzes_the_polyfill_alone() {
    let polyfill = |returned: &str, body: &str| {
        format!(
            "<?php\n\nif (!function_exists('str_starts_with')) {{\n    function str_starts_with(string $haystack, string $needle){returned}\n    {{\n        return {body};\n    }}\n}}\n"
        )
    };
    let caller =
        |name: &str| format!("<?php\n\nfunction {name}(): bool\n{{\n    return str_starts_with('ab', 'a');\n}}\n");
    let files = |returned: &str, body: &str| {
        project(&[
            ("lib/polyfills.php", polyfill(returned, body).as_str()),
            ("app/first.php", caller("first").as_str()),
            ("app/second.php", caller("second").as_str()),
        ])
    };
    let messages = |service: &IncrementalAnalysisService| {
        let mut messages: Vec<String> = service
            .last_issues()
            .expect("the service holds an analysis")
            .iter()
            .map(|issue| issue.message.clone())
            .collect();
        messages.sort();

        messages
    };

    let mut warm = analyzed(&files(": bool", "true"));
    for (returned, body) in [(": bool", "false"), (": int", "1"), ("", "false")] {
        let edited = files(returned, body);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        assert_eq!(
            warm.work().analyzed_files,
            HashSet::from_iter([FileId::new(b"lib/polyfills.php")]),
            "the polyfill `{returned}` returning `{body}`"
        );
        assert_eq!(messages(&warm), messages(&analyzed(&edited)));
    }
}

/// Spec section 22: a class's `use` names its header's traits and the `Defaults` trait of each interface with a
/// default body, so the file of each is an input. A header trait that turns into an interface, or an interface
/// that gains or loses its last default body, leaves the compiled class stale.
#[test]
fn a_class_lists_the_files_of_its_header_traits_and_of_its_interfaces_default_bodies_as_inputs() {
    let database = project(&[
        ("app/Page.sharp", "namespace App;\n\npublic class Page : HasSlug, HasDesign\n{\n}\n"),
        (
            "app/HasSlug.php",
            "<?php\n\nnamespace App;\n\ntrait HasSlug\n{\n    public function slug(): string\n    {\n        return 'slug';\n    }\n}\n",
        ),
        (
            "app/HasDesign.sharp",
            "namespace App;\n\npublic interface HasDesign\n{\n    string designKey() => \"design\";\n}\n",
        ),
    ]);

    let compiled = compile(&mut analyzed(&database), empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Page.sharp")),
        ["app/HasDesign.sharp", "app/HasSlug.php", "app/Module.sharp", "app/Page.sharp"]
    );
}

#[test]
fn each_input_is_stamped_once_however_many_files_name_it() {
    let database = shop_project(&shop(MONEY, RATE));
    let mut service = analyzed(&database);
    let stamped: std::sync::Mutex<std::collections::BTreeMap<Vec<u8>, usize>> = std::sync::Mutex::default();

    compile(&mut service, |path| {
        *stamped.lock().unwrap().entry(path.to_vec()).or_default() += 1;
        empty_stamp(path)
    });
    let stamped = stamped.into_inner().unwrap();

    assert!(stamped.contains_key(b"app/Money.sharp".as_slice()), "{stamped:?}");
    assert!(stamped.values().all(|count| *count == 1), "{stamped:?}");
}

#[test]
fn a_signature_edit_in_a_dependency_gives_its_dependents_new_keys() {
    let before = shop_project(&shop(MONEY, RATE));
    let after = shop_project(&shop(&MONEY.replace("int amount()", "int amount(int scale = 1)"), RATE));

    let before = compile(&mut analyzed(&before), empty_stamp);
    let after = compile(&mut analyzed(&after), empty_stamp);

    assert_ne!(compiled_key(accepted(&before, "app/Order.sharp")), compiled_key(accepted(&after, "app/Order.sharp")));
    // `Cash` inherits the method and holds no code that reads it.
    assert_eq!(compiled_key(accepted(&before, "app/Cash.sharp")), compiled_key(accepted(&after, "app/Cash.sharp")));
    assert_eq!(
        compiled_key(accepted(&before, "app/Unrelated.sharp")),
        compiled_key(accepted(&after, "app/Unrelated.sharp"))
    );
}

#[test]
fn a_body_edit_that_keeps_the_return_refreshes_the_dependents_stamps_and_keeps_their_keys() {
    let before = shop_project(&shop(MONEY, RATE));
    let after = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));

    let before_compiled = compile(&mut analyzed(&before), database_stamp(&before));
    let after_compiled = compile(&mut analyzed(&after), database_stamp(&after));

    let order_before = accepted(&before_compiled, "app/Order.sharp");
    let order_after = accepted(&after_compiled, "app/Order.sharp");
    assert_eq!(compiled_key(order_before), compiled_key(order_after));
    let money = |compiled: &BTreeMap<String, Compilation>| {
        inputs(accepted_inputs(compiled, "app/Order.sharp"))
            .into_iter()
            .find(|input| input.path == b"app/Money.sharp")
            .map(|input| input.hash)
    };
    assert_ne!(money(&before_compiled), money(&after_compiled));
    assert_eq!(money(&after_compiled), Some(source_hash(MONEY.replace("return 1;", "return 2;").as_bytes())));
}

/// A body edit to a file others read changes the stamp the generation lists for it and nothing in their code, so it
/// leaves their compiled files as they were.
#[test]
fn a_body_edit_of_a_file_others_read_keeps_their_compiled_code() {
    let before = shop_project(&shop(MONEY, RATE));
    let after = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));

    let before_compiled = compile(&mut analyzed(&before), database_stamp(&before));
    let after_compiled = compile(&mut analyzed(&after), database_stamp(&after));

    for name in ["app/Order.sharp", "app/Rates.sharp"] {
        assert_eq!(accepted(&before_compiled, name), accepted(&after_compiled, name), "{name}'s compiled code");
        assert_ne!(accepted_inputs(&before_compiled, name), accepted_inputs(&after_compiled, name), "{name}'s inputs");
    }
}

#[test]
fn an_inherited_member_is_read_from_the_class_that_declares_it() {
    let reader = "namespace App;\n\npublic class Reader\n{\n    public int read(Cash cash)\n    {\n        return cash.amount();\n    }\n}\n";
    let files = |money: &str| {
        let mut files = shop(money, RATE);
        files.push(("app/Reader.sharp", reader.to_string()));
        files
    };
    let before = shop_project(&files(MONEY));
    let after = shop_project(&files(&MONEY.replace("int amount()", "int amount(int scale = 1)")));

    let before = compile(&mut analyzed(&before), empty_stamp);
    let after = compile(&mut analyzed(&after), empty_stamp);

    assert!(input_paths(accepted_inputs(&before, "app/Reader.sharp")).contains(&"app/Money.sharp".to_string()));
    assert_ne!(compiled_key(accepted(&before, "app/Reader.sharp")), compiled_key(accepted(&after, "app/Reader.sharp")));
}

const TEXT: &str = "namespace Sharp;\n\nextern global.ucfirst uses none;\n\npublic class Text\n{\n    public static string capitalized(string text) => global.ucfirst(text);\n}\n";
const TITLE: &str = "namespace App;\n\nimport Sharp.Text;\n\npublic class Title\n{\n    public string of(string name)\n    {\n        return Text.capitalized(name);\n    }\n}\n";
const TEXT_PATH: &str = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp";

#[test]
fn a_caller_inlines_the_library_form_and_a_library_body_edit_changes_its_key() {
    let before = project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]);
    let lowered = TEXT.replace("ucfirst", "lcfirst");
    let after = project(&[(TEXT_PATH, lowered.as_str()), ("app/Title.sharp", TITLE)]);

    let before = compile(&mut analyzed(&before), empty_stamp);
    let after = compile(&mut analyzed(&after), empty_stamp);

    let title = accepted(&before, "app/Title.sharp");
    assert!(title.windows(b"ucfirst".len()).any(|window| window == b"ucfirst"), "the form is inlined");
    accepted(&before, TEXT_PATH);
    assert_ne!(compiled_key(title), compiled_key(accepted(&after, "app/Title.sharp")));
}

const MAP_MEMBERS_PATH: &str = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/MapMembers.sharp";
const MAP_MEMBERS: &str = "namespace Sharp;\n\nimport Sharp.Internal;\n\nextern Internal.containsKey uses none;\n\npublic static class MapMembers\n{\n    extension<TKey, TValue>(Map<TKey, TValue> map)\n    {\n        public bool has(TKey key) => Internal.containsKey(map, key);\n    }\n}\n";
const PROBE_PATH: &str = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Probe.sharp";
const PROBE: &str = "namespace Sharp;\n\npublic class Probe\n{\n    public bool found(Map<string, string> map, string key) => map.has(key);\n}\n";

/// A standard library file's call of a member whose body is one call of an engine function runs as that call, as a
/// project's does, with no call of the member's own method between.
#[test]
fn a_library_file_calls_the_engine_function_a_member_whose_body_is_that_call_runs() {
    let database = project(&[(MAP_MEMBERS_PATH, MAP_MEMBERS), (PROBE_PATH, PROBE)]);

    let compiled = compile(&mut analyzed(&database), empty_stamp);

    let probe = accepted(&compiled, PROBE_PATH);
    assert!(probe.windows(b"containsKey".len()).any(|window| window == b"containsKey"), "the engine call is inlined");
    assert!(!probe.windows(b"MapMembers".len()).any(|window| window == b"MapMembers"), "no call of the member remains");
}

/// A library file that inlined a member's form is compiled again when the form's body changes.
#[test]
fn a_leaf_form_edit_changes_the_key_of_the_library_file_that_inlined_it() {
    let edited = MAP_MEMBERS.replace("containsKey", "removeKey");
    let before = project(&[(MAP_MEMBERS_PATH, MAP_MEMBERS), (PROBE_PATH, PROBE)]);
    let after = project(&[(MAP_MEMBERS_PATH, edited.as_str()), (PROBE_PATH, PROBE)]);

    let before = compile(&mut analyzed(&before), empty_stamp);
    let after = compile(&mut analyzed(&after), empty_stamp);

    assert_ne!(compiled_key(accepted(&before, PROBE_PATH)), compiled_key(accepted(&after, PROBE_PATH)));
}

/// Decision 13: the standard library's forms come from the library files `compile` lowers and accepts, so neither a
/// library file it refuses for an error nor one the database holds as a package's, which it doesn't lower, gives
/// one.
#[test]
fn the_library_forms_come_only_from_the_library_files_the_compile_accepts() {
    let words = "namespace Sharp;\n\npublic class Words\n{\n    public static string loud(string text) => global.ucfirst(text);\n\n    public int wrong() => \"one\";\n}\n";
    let quiet = "namespace Sharp;\n\npublic class Quiet\n{\n    public static string low(string text) => global.lcfirst(text);\n}\n";
    let mut database =
        project(&[(TEXT_PATH, TEXT), ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Words.sharp", words)]);
    let name = "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Quiet.sharp";
    let mut packaged = File::new(
        Cow::Borrowed(name.as_bytes()),
        FileType::Vendored,
        Some(Path::new("/project").join(name)),
        Cow::Borrowed(quiet.as_bytes()),
    );
    packaged.is_standard_library = true;
    database.add(packaged);
    let mut service = analyzed(&database);

    let forms = service.standard_library_forms(|issues| issues).expect("the library lowers");
    let compiled = compile(&mut service, empty_stamp);

    let members: Vec<String> = forms
        .iter()
        .map(|(class, member, _)| format!("{}::{}", String::from_utf8_lossy(class), String::from_utf8_lossy(member)))
        .collect();
    assert_eq!(members, ["Sharp\\Text::capitalized"]);
    assert!(matches!(
        compiled["vendor/heyjordanparker/php-sharp-composer/library/Sharp/Words.sharp"],
        Compilation::Refused(_)
    ));
    assert!(!compiled.contains_key(name));
}

/// Two compiles of the same library sources write the same codex bytes, as two runs of `mago compile` must, so a
/// release's codex depends on its sources alone. Each map a compile builds in this one process draws its own seed
/// where a map's order follows one.
#[test]
fn two_compiles_of_the_same_library_write_the_same_codex() {
    let library: Vec<(String, String)> = (0..12)
        .map(|index| {
            (
                format!("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part{index}.sharp"),
                format!(
                    "namespace Sharp;\n\npublic class Part{index}\n{{\n    public static int value() => {index};\n}}\n"
                ),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = library.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
    let codex = || {
        let mut service = analyzed(&project(&files));
        let codex = service.library_codex(|issues| issues).expect("the library compiles");

        codex.encode("1.2.3", [0; 16]).expect("the codex encodes")
    };

    assert_eq!(codex(), codex());
}

/// A compile of the library after an edit writes the codex a compile of the edited library from scratch writes, so
/// a library file added since the last compile is in it with every other.
#[test]
fn an_incremental_compile_of_the_library_writes_the_codex_a_compile_from_scratch_writes() {
    let library: Vec<(String, String)> = (0..13)
        .map(|index| {
            (
                format!("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part{index}.sharp"),
                format!(
                    "namespace Sharp;\n\npublic class Part{index}\n{{\n    public static int value() => {index};\n}}\n"
                ),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = library.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
    let edited = project(&files);
    let mut service = analyzed(&project(&files[..12]));
    service.update_database(edited.read_only());
    service.analyze_incremental(None).expect("the edit analyzes");
    let codex = |service: &mut IncrementalAnalysisService| {
        let codex = service.library_codex(|issues| issues).expect("the library compiles");

        codex.encode("1.2.3", [0; 16]).expect("the codex encodes")
    };

    assert_eq!(codex(&mut service), codex(&mut analyzed(&edited)));
}

/// A library file whose lowering panics fails the library's forms with the internal compiler error, where its forms
/// would leave unseen. Its errors refuse nothing here, as the hosts' compile's don't, and an `emit` in a project with
/// no dispatcher, which only a project without the standard library is, is code the bridge doesn't survive.
#[test]
fn a_library_file_whose_lowering_panics_fails_the_library_forms_with_the_internal_compiler_error() {
    let menu = "namespace Sharp;\n\npublic class Menu\n{\n    public static async void names()\n    {\n        await emit new Menu();\n    }\n}\n";
    let database =
        project(&[(TEXT_PATH, TEXT), ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Menu.sharp", menu)]);
    let mut service = analyzed(&database);

    let Err(OrchestratorError::General(message)) = service.standard_library_forms(|_| IssueCollection::default())
    else {
        panic!("the library's forms ignore the panic");
    };

    assert_eq!(
        message,
        "Internal compiler error: the lowering of vendor/heyjordanparker/php-sharp-composer/library/Sharp/Menu.sharp panicked: internal error: entered unreachable code: the checker refuses an `emit` in a project without a dispatcher"
    );
}

/// A function several polyfill files declare, each its own way, is read as the declaration the codebase keeps,
/// never as the one its map of files happens to list last. So every compile of one tree gives the PHP# file that
/// calls it one key, whichever order the process walks the files in.
#[test]
fn a_function_several_files_declare_is_read_in_its_caller_key_as_the_declaration_the_codebase_keeps() {
    let text = TEXT.replace("ucfirst", "shout");
    let polyfills: Vec<(String, String)> = ["string", "?string", "int|string", "float|string", "bool|string"]
        .iter()
        .enumerate()
        .map(|(index, parameter)| {
            (
                format!("vendor/acme/polyfill/bootstrap{index}.php"),
                format!("<?php\n\nif (!\\function_exists('shout')) {{\n    function shout({parameter} $text): string\n    {{\n        return (string) $text;\n    }}\n}}\n"),
            )
        })
        .collect();
    let key = |polyfills: &[(String, String)]| {
        let mut files: Vec<(&str, &str)> =
            polyfills.iter().map(|(name, code)| (name.as_str(), code.as_str())).collect();
        files.push((TEXT_PATH, text.as_str()));
        let mut service = analyzed(&project(&files));
        let kept = service.codebase().get_function(word("shout")).expect("the codebase keeps one `shout`").span.file_id;

        (kept, compiled_key(accepted(&compile(&mut service, empty_stamp), TEXT_PATH)))
    };

    let (kept, every) = key(&polyfills);
    let kept = polyfills.iter().find(|(name, _)| FileId::new(name.as_bytes()) == kept).expect("a polyfill is kept");
    let (_, alone) = key(std::slice::from_ref(kept));

    assert_eq!(every, alone, "the caller reads `shout` as {}", kept.0);
}

/// Spec section 21: a lambda's function type lists the effects of each body it calls, in any file, so the file
/// of each body a call reaches is an input, along every chain of calls. An edit two calls away that gives or takes
/// an effect changes the lambda's type text and its key on a warm compile, as on a clean one. An edit that keeps
/// the effects keeps the key.
#[test]
fn a_body_edit_two_calls_away_that_changes_its_effects_changes_the_callers_function_type() {
    let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
    let clerk =
        "namespace App;\n\npublic class Clerk\n{\n    public int count(Meter meter) => new Ledger().tally(meter);\n}\n";
    let ledger = |tally: &str| {
        format!("namespace App;\n\npublic class Ledger\n{{\n    public int tally(Meter meter) => {tally};\n}}\n")
    };
    // Desk names neither `Ledger` nor its method, so only the effects reach its file from there.
    let desk = "namespace App;\n\npublic class Desk\n{\n    internal Any? counter(Clerk clerk, Meter meter) => () => clerk.count(meter);\n}\n";
    let files = |tally: &str| {
        let ledger = ledger(tally);

        project(&[
            ("app/Meter.sharp", meter),
            ("app/Clerk.sharp", clerk),
            ("app/Ledger.sharp", ledger.as_str()),
            ("app/Desk.sharp", desk),
        ])
    };
    let spells = |bytes: &[u8], text: &[u8]| bytes.windows(text.len()).any(|window| window == text);

    let (pure, kept, metered) = (files("1"), files("2"), files("meter.now()"));
    for (before, after, text) in
        [(&pure, &metered, b"Function<int() uses App.Meter>".as_slice()), (&metered, &pure, b"Function<int()>")]
    {
        let mut warm = analyzed(before);
        let before_compiled = compile(&mut warm, empty_stamp);
        warm.update_database(after.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm_compiled = compile(&mut warm, empty_stamp);
        let clean_compiled = compile(&mut analyzed(after), empty_stamp);

        let desk = accepted(&warm_compiled, "app/Desk.sharp");
        let desk_inputs = accepted_inputs(&warm_compiled, "app/Desk.sharp");
        assert!(input_paths(desk_inputs).contains(&"app/Ledger.sharp".to_string()), "{:?}", input_paths(desk_inputs));
        assert!(spells(desk, text), "{}", String::from_utf8_lossy(text));
        assert_ne!(compiled_key(accepted(&before_compiled, "app/Desk.sharp")), compiled_key(desk));
        assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled));
    }

    let pure = compile(&mut analyzed(&pure), empty_stamp);
    let kept = compile(&mut analyzed(&kept), empty_stamp);
    assert_eq!(
        compiled_key(accepted(&pure, "app/Desk.sharp")),
        compiled_key(accepted(&kept, "app/Desk.sharp")),
        "an edit that keeps the effects keeps the key"
    );
}

/// A save solves the effects of the groups of methods its edit changed, and of their callers only where an answer
/// comes out different, with the errors a first build of the edit finds.
#[test]
fn an_edit_solves_the_effects_of_the_callers_whose_answer_it_changes() {
    let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
    let tick = |price: &str| {
        format!(
            "namespace App;\n\npublic class Tick\n{{\n    public Tick(private Meter meter) {{ }}\n\n    public int price() => {price};\n}}\n"
        )
    };
    let order = "namespace App;\n\npublic class Order\n{\n    public Order(private Tick tick) { }\n\n    public int price() => this.tick.price();\n}\n";
    let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Order order) { }\n\n    public int total => this.order.price();\n}\n";
    let other = "namespace App;\n\npublic class Other\n{\n    public int one() => 1;\n\n    public int two() => this.one() + 1;\n\n    public int three() => this.two() + 1;\n}\n";
    let files = |price: &str| {
        let tick = tick(price);

        project(&[
            ("app/Meter.sharp", meter),
            ("app/Tick.sharp", tick.as_str()),
            ("app/Order.sharp", order),
            ("app/Cart.sharp", cart),
            ("app/Other.sharp", other),
        ])
    };
    let states = [files("1"), files("this.meter.now()"), files("2"), files("1 + 2")];

    let mut warm = analyzed(&states[0]);
    let first = warm.work().groups_solved;
    let mut solved = Vec::new();
    for edit in [&states[1], &states[2], &states[3]] {
        let before = warm.work().groups_solved;
        warm.update_database(edit.read_only());
        let found = messages(&warm.analyze_incremental(None).expect("the warm path runs").issues);
        solved.push(warm.work().groups_solved - before);
        let mut fresh = analyzed_for_lowering(edit);
        assert_eq!(found, messages(&fresh.analyze().expect("the analysis runs").issues));
    }

    // An effect added three calls from the getter reaches each caller, and so does taking it away.
    assert!(solved[0] < first && solved[1] == solved[0], "{first} {solved:?}");
    // An edit that keeps the answer stops at the three bodies of the file it edits: `price`, the constructor and `parse`.
    assert_eq!(solved[2], 3, "{first} {solved:?}");
}

/// Spec section 6.1: a getter reaches no effect. An edit that gives one an effect, after an earlier compile of the
/// same service, refuses the getter's file with the error and compiles what a clean compile of the edit compiles,
/// and the edit's analysis and its compile solve the project's effects once between them.
#[test]
fn an_edit_that_gives_a_getter_an_effect_refuses_it_as_a_clean_compile_does_solving_the_effects_once() {
    let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
    let order = "namespace App;\n\npublic class Order\n{\n    public int price(Meter meter) => meter.now();\n}\n";
    let files = |total: &str| {
        let cart = format!(
            "namespace App;\n\npublic class Cart\n{{\n    public Cart(private Order order, private Meter meter) {{ }}\n\n    public int total => {total};\n}}\n"
        );

        project(&[("app/Meter.sharp", meter), ("app/Order.sharp", order), ("app/Cart.sharp", cart.as_str())])
    };
    let (quiet, metered) = (files("1"), files("this.order.price(this.meter)"));

    let mut warm = analyzed(&quiet);
    let quiet_compiled = compile(&mut warm, empty_stamp);
    assert!(matches!(quiet_compiled.get("app/Cart.sharp"), Some(Compilation::Accepted(_))), "{quiet_compiled:?}");
    warm.update_database(metered.read_only());
    let before_edit = warm.work().solves;
    warm.analyze_incremental(None).expect("the warm path runs");
    let warm_compiled = compile(&mut warm, empty_stamp);
    let solves = warm.work().solves - before_edit;

    let Some(Compilation::Refused(errors)) = warm_compiled.get("app/Cart.sharp") else {
        panic!("the getter's file is refused: {warm_compiled:?}");
    };
    assert_eq!(
        messages(errors),
        [
            "`Cart.total`'s `get` reaches `Order.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
        ]
    );
    assert_eq!(bodies(&warm_compiled), bodies(&compile(&mut analyzed(&metered), empty_stamp)));
    assert_eq!(solves, 1, "the edit's analysis and compile solve the effects once");
}

/// The service a later run restores from the analysis `first` stored in `objects`, over `database`, the project as
/// that run finds it.
fn restored(
    first: &IncrementalAnalysisService,
    objects: &mago_objects::Objects,
    database: &Database<'static>,
) -> IncrementalAnalysisService {
    let root = first.persist(b"key", 0, objects).expect("the state is stored").expect("the service holds state");
    let mut restored = IncrementalAnalysisService::new(
        database.read_only(),
        prelude,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work();
    let folders = mago_database::membership::CanonicalFolders::default();
    assert!(restored.restore(objects, root, b"key", None, &folders).expect("the restore runs"), "the state restores");

    restored
}

/// A metered project: `app/Cart.sharp`'s getter `total` reads `this.order.price(this.meter)` when `metered`, and `1`
/// otherwise, where `Order.price` calls `Meter.now`, a member of an effect class.
fn metered_project(metered: bool, order: &str) -> Database<'static> {
    let total = if metered { "this.order.price(this.meter)" } else { "1" };
    let cart = format!(
        "namespace App;\n\npublic class Cart\n{{\n    public Cart(private Order order, private Meter meter) {{ }}\n\n    public int total => {total};\n}}\n"
    );

    project(&[("app/Meter.sharp", METER), ("app/Order.sharp", order), ("app/Cart.sharp", cart.as_str())])
}

const METER: &str = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";

const METERED_ORDER: &str =
    "namespace App;\n\npublic class Order\n{\n    public int price(Meter meter) => meter.now();\n}\n";

/// A body edit in a later run, a newline after `app/Order.sharp`'s class, keeps every file's effect summaries, so
/// that run neither solves the project's effects nor reads a file's summaries: it reads the solve the last run
/// stored, and compiles what a clean compile of the edit compiles.
#[test]
fn a_body_edit_that_keeps_every_effect_summary_solves_no_effects_and_decodes_no_summary() {
    let base = metered_project(false, METERED_ORDER);
    let edited = metered_project(false, &format!("{METERED_ORDER}\n"));
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let compiled = compile(&mut later, empty_stamp);

    let work = later.work();
    assert_eq!((work.solves, work.summaries_read), (0, 0), "solves, then summaries read");
    assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
}

/// An edit in a later run that only moves lines, as a line added to a body above an error does, moves every position
/// the stored solve holds, so that run solves no effects and refuses the getter at the lines a clean compile of the edit
/// refuses it at.
#[test]
fn an_edit_that_moves_lines_solves_no_effects_and_refuses_at_the_moved_lines() {
    let cart = |idle: &str| {
        format!(
            "namespace App;\n\npublic class Cart\n{{\n    public Cart(private Order order, private Meter meter) {{ }}\n\n    public int idle()\n    {{\n{idle}        const add = (int left) => left + 1;\n\n        return add(1);\n    }}\n\n    public int total => this.order.price(this.meter);\n\n    public void each(List<int> prices)\n    {{\n        let sum = 0;\n        prices.map((int price) => this.order.price(this.meter) + price + sum);\n    }}\n}}\n"
        )
    };
    let files = |idle: &str| {
        let cart = cart(idle);

        project(&[("app/Meter.sharp", METER), ("app/Order.sharp", METERED_ORDER), ("app/Cart.sharp", cart.as_str())])
    };
    let states =
        [files(""), files("        const one = 1;\n"), files("        const one = 1;\n        const two = 2;\n")];
    let refused = |compiled: &std::collections::BTreeMap<String, Compilation>| match compiled.get("app/Cart.sharp") {
        Some(Compilation::Refused(errors)) => format!("{errors:#?}"),
        other => panic!("the getter's file is refused: {other:?}"),
    };
    let mut earlier = analyzed(&states[0]);
    refused(&compile(&mut earlier, empty_stamp));
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    // The second move starts from the solve the first one moved, which the run before it stored.
    for edited in [&states[1], &states[2]] {
        let mut later = restored(&earlier, &objects, edited);
        later.analyze_incremental(None).expect("the recheck runs");
        let compiled = compile(&mut later, empty_stamp);

        let work = later.work();
        assert_eq!((work.solves, work.summaries_read), (0, 0), "solves, then summaries read");
        let clean = compile(&mut analyzed(edited), empty_stamp);
        assert_eq!(refused(&compiled), refused(&clean));
        assert_eq!(bodies(&compiled), bodies(&clean));
        earlier = later;
    }
}

/// Spec section 6.1: an edit in a later run that gives a getter an effect changes its file's effect summaries, so
/// that run solves the effects again and refuses the getter as a clean compile of the edit does.
#[test]
fn an_edit_that_changes_an_effect_summary_solves_again_and_matches_a_clean_compile() {
    let base = metered_project(false, METERED_ORDER);
    let edited = metered_project(true, METERED_ORDER);
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let compiled = compile(&mut later, empty_stamp);

    let Some(Compilation::Refused(errors)) = compiled.get("app/Cart.sharp") else {
        panic!("the getter's file is refused: {compiled:?}");
    };
    assert_eq!(
        messages(errors),
        [
            "`Cart.total`'s `get` reaches `Order.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
        ]
    );
    assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
}

const PARENT: &str =
    "namespace App;\n\npublic abstract class PARENT\n{\n    public virtual int price(Meter meter) => 1;\n}\n";

/// Spec section 6.1: an edit in a later run that gives `Sale` a new parent, `Basic` in place of `Plain`, keeps every
/// file's effect summaries, since the two names are as long, but makes `Sale.price` an override of the `Basic.price`
/// that the getter `Cart.total` calls. The solve reads the classes' parents, so that run solves again and refuses
/// the getter as a clean compile of the edit does.
#[test]
fn an_edit_that_changes_a_class_s_parent_and_keeps_every_summary_solves_again() {
    let cart = "namespace App;\n\npublic class Cart\n{\n    public Cart(private Basic item, private Meter meter) { }\n\n    public int total => this.item.price(this.meter);\n}\n";
    let files = |sale_parent: &str| {
        let sale = format!(
            "namespace App;\n\npublic class Sale : {sale_parent}\n{{\n    public override int price(Meter meter) => meter.now();\n}}\n"
        );
        let (basic, plain) = (PARENT.replace("PARENT", "Basic"), PARENT.replace("PARENT", "Plain"));

        project(&[
            ("app/Meter.sharp", METER),
            ("app/Basic.sharp", basic.as_str()),
            ("app/Plain.sharp", plain.as_str()),
            ("app/Sale.sharp", sale.as_str()),
            ("app/Cart.sharp", cart),
        ])
    };
    let (base, edited) = (files("Plain"), files("Basic"));
    let mut first = analyzed(&base);
    let before = compile(&mut first, empty_stamp);
    assert!(matches!(before.get("app/Cart.sharp"), Some(Compilation::Accepted(_))), "{before:?}");
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let compiled = compile(&mut later, empty_stamp);

    let Some(Compilation::Refused(errors)) = compiled.get("app/Cart.sharp") else {
        panic!("the getter's file is refused: {compiled:?}");
    };
    assert_eq!(
        messages(errors),
        [
            "`Cart.total`'s `get` reaches `Sale.price`, which calls `Meter.now` with the effect `Meter`, and a property's read has no effects."
        ]
    );
    assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
}

/// A lawful project whose `Money.kept` runs `kept`, and whose `Digits` states a law of its own.
fn reaching_project(kept: &str) -> Database<'static> {
    let money = format!(
        "namespace App.Shared;\n\npublic class Money\n{{\n    public static int kept(int a) => {kept};\n\n    law keeps(int a) => Money.kept(a) == a;\n}}\n"
    );

    project(&[
        ("app/Shared/Money.sharp", money.as_str()),
        (
            "app/Shared/Digits.sharp",
            "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    law keepsAll(int a) => Digits.keep(a) == a;\n}\n",
        ),
    ])
}

/// The files the laws of `app/Shared/Money.sharp` reach, by their names, as the compile of `service` gave its law
/// check.
fn money_law_reach(service: &mut IncrementalAnalysisService) -> Vec<String> {
    let money = FileId::new(b"app/Shared/Money.sharp");
    let mut reached = Vec::new();
    fresh(
        service,
        empty_stamp,
        |_, reach, _| {
            reached = reach.files(money).to_vec();
            Ok(HashMap::default())
        },
        &Library::default(),
        |issues| issues,
    )
    .expect("the compile runs");
    let database = service.database();
    let mut names: Vec<String> = reached
        .iter()
        .map(|file_id| String::from_utf8_lossy(&database.get(file_id).expect("a reached file exists").name).into())
        .collect();
    names.sort_unstable();

    names
}

/// A body edit in a later run, a newline after `app/Shared/Money.sharp`'s class, changes no declaration and no
/// reference edge, so that run's compile reads the law reach the last run stored, and walks no law's reach.
#[test]
fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_law_reach() {
    let base = reaching_project("a");
    let edited = project(&[
        (
            "app/Shared/Money.sharp",
            "namespace App.Shared;\n\npublic class Money\n{\n    public static int kept(int a) => a;\n\n    law keeps(int a) => Money.kept(a) == a;\n}\n\n",
        ),
        (
            "app/Shared/Digits.sharp",
            "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    law keepsAll(int a) => Digits.keep(a) == a;\n}\n",
        ),
    ]);
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let reached = money_law_reach(&mut later);

    assert_eq!(later.work().reach_walks, 0, "the compile walked the reach");
    assert_eq!(reached, money_law_reach(&mut analyzed(&edited)));
}

/// A body edit in a later run, a newline after `app/Order.sharp`'s class, which `app/Cart.sharp`'s getter calls,
/// changes no declaration and no reference edge, so that run's compile reads the cascade walk the last run stored,
/// walks no cascade edge, and compiles what a clean compile of the edit compiles.
#[test]
fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_cascade_walk() {
    let base = metered_project(true, METERED_ORDER);
    let edited = metered_project(true, &format!("{METERED_ORDER}\n"));
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    assert_eq!(first.work().cascade_walks, 1, "the first compile's walks");
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let compiled = compile(&mut later, empty_stamp);

    assert_eq!(later.work().cascade_walks, 0, "the compile walked the cascade");
    assert_eq!(bodies(&compiled), bodies(&compile(&mut analyzed(&edited), empty_stamp)));
}

/// A body edit in a later run names the codebase's declarations once in its recheck, once in its compile and once
/// in its persist, and every query of the pass or the persist reads that name.
#[test]
fn an_edit_names_its_declarations_once_per_persist_and_once_per_pass() {
    let base = metered_project(true, METERED_ORDER);
    let edited = metered_project(true, &format!("{METERED_ORDER}\n"));
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let mut later = restored(&first, &objects, &edited);
    let seen = std::cell::Cell::new(0);
    let named = |service: &IncrementalAnalysisService| {
        let total = service.work().declarations_names;

        total - seen.replace(total)
    };
    named(&later);

    later.analyze_incremental(None).expect("the recheck runs");
    let rechecked = named(&later);
    compile(&mut later, empty_stamp);
    let compiled = named(&later);
    later.persist(b"key", 0, &objects).expect("the state is stored");
    let persisted = named(&later);

    assert_eq!((rechecked, compiled, persisted), (1, 1, 1), "the recheck's, the compile's and the persist's names");
}

/// A body edit in a later run that adds a call of `Digits.keep`, whose class states a law, to `Money.kept`, which
/// `Money`'s law runs, adds a reference edge, so `Money`'s law reaches `Digits` as a clean compile's does.
#[test]
fn a_body_edit_that_adds_a_call_reaches_the_new_callee_s_laws() {
    let base = reaching_project("a");
    let edited = reaching_project("Digits.keep(a)");
    let mut first = analyzed(&base);
    assert_eq!(money_law_reach(&mut first), ["app/Shared/Money.sharp"]);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let reached = money_law_reach(&mut later);

    assert_eq!(reached, ["app/Shared/Digits.sharp", "app/Shared/Money.sharp"]);
    assert_eq!(reached, money_law_reach(&mut analyzed(&edited)));
}

/// A project, as its composer.json marks its files, whose `app/Shop/Cart.sharp` is `cart` and whose `Cart.total`,
/// which nothing uses, is too wide.
fn wide_project(cart: &str) -> Database<'static> {
    wide_project_of(&[("app/Shop/Cart.sharp", cart)])
}

/// A project of files, each a workspace-relative name and its contents, as its composer.json and the standard
/// library's mark them: a file under the library's package is the library's, and every other file is the project's.
fn wide_project_of(files: &[(&str, &str)]) -> Database<'static> {
    let mut database = Database::new(DatabaseConfiguration::new(Path::new("/project"), vec![], vec![], vec![], vec![]));
    for (name, contents) in files {
        let mut file = File::new(
            Cow::Owned(name.as_bytes().to_vec()),
            FileType::Host,
            Some(Path::new("/project").join(name)),
            Cow::Owned(contents.as_bytes().to_vec()),
        );
        file.is_standard_library = name.starts_with("vendor/heyjordanparker/php-sharp-composer/");
        file.is_project = !file.is_standard_library;
        database.add(file);
    }

    database
}

/// `app/Shop/Cart.sharp` before a later run's edit.
const CART: &str = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => 1;\n}\n";

/// The too-wide errors the analysis `service` holds, each by its message and the line its member's name is on.
fn too_wide_lines(service: &IncrementalAnalysisService) -> Vec<(String, u32)> {
    service
        .last_issues()
        .expect("the service holds an analysis")
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
        .map(|issue| {
            let span = issue.primary_span().expect("a too-wide error names its member");
            let file = service.database().get(&span.file_id).expect("the member's file exists");

            (issue.message.clone(), file.line_number(span.start.offset) + 1)
        })
        .collect()
}

/// The too-wide errors of `Cart` on line `cart` and of `Cart.total` on line `total`, which nothing uses.
fn too_wide_at(cart: u32, total: u32) -> Vec<(String, u32)> {
    vec![
        ("`Cart` is public, and nothing outside `App.Shop` uses it.".to_owned(), cart),
        ("`Cart.total` is public, and nothing outside `Cart` uses it.".to_owned(), total),
    ]
}

/// A body edit in a later run, `Cart.total` returning 2, changes no declaration and no reference edge, so that
/// run's project-wide pass reads the too-wide and unused-class findings the last run stored, and looks for none.
#[test]
fn a_body_edit_that_adds_no_reference_edge_reads_the_stored_too_wide_findings() {
    let base = wide_project(CART);
    let edited = wide_project(&CART.replace("=> 1", "=> 2"));
    let first = analyzed(&base);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");

    assert_eq!(later.work().use_checks, 0, "the pass looked for the findings");
    assert_eq!(too_wide_lines(&later), too_wide_at(3, 5));
    assert_eq!(too_wide_lines(&later), too_wide_lines(&analyzed(&edited)));
}

/// A comment line a later run adds above `Cart`'s class moves `Cart.total` a line down, and the too-wide error the
/// stored findings give reports it on its new line, as a clean analysis does.
#[test]
fn a_body_edit_above_a_too_wide_member_reports_it_on_its_own_line() {
    let base = wide_project(CART);
    let edited = wide_project(&CART.replace("\n\npublic class", "\n\n// A cart of the shop.\npublic class"));
    let first = analyzed(&base);
    assert_eq!(too_wide_lines(&first), too_wide_at(3, 5));
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");

    assert_eq!(too_wide_lines(&later), too_wide_at(4, 6));
    assert_eq!(too_wide_lines(&later), too_wide_lines(&analyzed(&edited)));
}

/// A class of the standard library that no project names.
const SLUG: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Slug.sharp",
    "namespace Sharp.Text;\n\npublic class Slug\n{\n    public string text() => \"\";\n}\n",
);

/// A class a later run adds to the shop, which nothing uses.
const LINE: &str = "namespace App.Shop;\n\npublic class Line\n{\n    public int count() => 1;\n}\n";

/// Spec section 5: the too-wide and unused-class errors are the project's, so a later run whose edit adds a class,
/// which makes the project-wide pass look again, decodes no stored class-like of another package's, as the prelude's,
/// and reports what a clean analysis of the edit reports. A body edit before it decodes what its population reads.
#[test]
fn a_later_run_s_too_wide_check_decodes_no_class_like_of_another_package() {
    let base = wide_project_of(&[SLUG, ("app/Shop/Cart.sharp", CART)]);
    let body_edited = wide_project_of(&[SLUG, ("app/Shop/Cart.sharp", &CART.replace("=> 1", "=> 2"))]);
    let added = wide_project_of(&[SLUG, ("app/Shop/Cart.sharp", CART), ("app/Shop/Line.sharp", LINE)]);
    let first = analyzed(&base);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let mut later = restored(&first, &objects, &body_edited);
    later.analyze_incremental(None).expect("the body edit's recheck runs");
    let stored = stored_of_other_packages(later.codebase());

    later.update_database(added.read_only());
    later.analyze_incremental(None).expect("the added class's recheck runs");

    assert_eq!(later.work().use_checks, 1, "the pass didn't look for the findings again");
    assert!(!stored.is_empty(), "no class-like of another package is stored");
    let decoded = decoded(&stored);
    assert_eq!(decoded, Vec::<&str>::new(), "{} of {} stored class-likes decoded", decoded.len(), stored.len());
    assert_eq!(too_wide_lines(&later), too_wide_lines(&analyzed(&added)));
}

/// Each class-like of another package than the project, the prelude's and the standard library's, whose metadata
/// `codebase` still holds as stored bytes, by the name it is declared by, sharing its entry with `codebase`.
fn stored_of_other_packages(codebase: &CodebaseMetadata) -> Vec<(String, Shared<ClassLikeMetadata>)> {
    codebase
        .class_like_rows()
        .iter()
        .filter(|(_, row)| !codebase.is_project_file(row.file_id))
        .filter_map(|(key, row)| Some((row.original_name, codebase.class_likes.get(key)?)))
        .filter(|(_, class_like)| !class_like.is_decoded())
        .map(|(name, class_like)| (String::from_utf8_lossy(name.as_bytes()).into_owned(), Shared::clone(class_like)))
        .collect()
}

/// The names of the class-likes of `stored` decoded since.
fn decoded(stored: &[(String, Shared<ClassLikeMetadata>)]) -> Vec<&str> {
    stored.iter().filter(|(_, class_like)| class_like.is_decoded()).map(|(name, _)| name.as_str()).collect()
}

/// A class of the standard library with a law, which a compile's law walk starts from.
const RATIO: (&str, &str) = (
    "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Math/Ratio.sharp",
    "namespace Sharp.Math;\n\npublic class Ratio\n{\n    public static int kept(int a) => a;\n\n    law keeps(int a) => Ratio.kept(a) == a;\n}\n",
);

/// Spec section 9: a compile's law walk, which a class a later run adds makes walk again, starts from the class-likes
/// with laws and keys each reference it follows, so it decodes no stored class-like of another package that has no
/// law, as the prelude's classes, while it still reaches what the library's law reaches.
#[test]
fn a_compile_s_law_walk_decodes_no_class_like_of_another_package_without_a_law() {
    let base = wide_project_of(&[SLUG, RATIO, ("app/Shop/Cart.sharp", CART)]);
    let edited = wide_project_of(&[SLUG, RATIO, ("app/Shop/Cart.sharp", CART), ("app/Shop/Line.sharp", LINE)]);
    let mut first = analyzed(&base);
    compile(&mut first, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the added class's recheck runs");
    let stored = stored_of_other_packages(later.codebase());
    let mut reached = Vec::new();

    fresh(
        &mut later,
        empty_stamp,
        |_, reach, _| {
            reached = reach.files(FileId::new(RATIO.0.as_bytes())).to_vec();
            Ok(HashMap::default())
        },
        &Library::default(),
        |issues| issues,
    )
    .expect("the compile runs");

    assert!(!stored.is_empty(), "no class-like of another package is stored");
    // The compile lowers the standard library's files, which reads their classes, so the walk is judged by the others.
    let lowered = ["Sharp\\Math\\Ratio", "Sharp\\Text\\Slug"];
    let decoded: Vec<&str> = decoded(&stored).into_iter().filter(|name| !lowered.contains(name)).collect();
    assert_eq!(decoded, Vec::<&str>::new(), "{} of {} stored class-likes decoded", decoded.len(), stored.len());
    assert_eq!(reached, [FileId::new(RATIO.0.as_bytes())], "the library's law reaches its own file");
}

/// One edit to the shop project, and the files the edit truly reaches.
struct Edit {
    name: &'static str,
    edited: &'static str,
    money: String,
    rate: String,
    deleted: bool,
    reaches: &'static [&'static str],
}

fn edits() -> Vec<Edit> {
    let edit = |name, edited, money: String, rate: &str, reaches| Edit {
        name,
        edited,
        money,
        rate: rate.to_string(),
        deleted: false,
        reaches,
    };

    vec![
        edit("a body edit", "app/Money.sharp", MONEY.replace("return 1;", "return 2;"), RATE, &[]),
        edit("a blank line", "app/Money.sharp", MONEY.replace("{\n    public", "{\n\n    public"), RATE, &[]),
        edit(
            "a moved member",
            "app/Money.sharp",
            "namespace App;\n\npublic class Money\n{\n    public int amount()\n    {\n        return 1;\n    }\n\n    public const int CENTS = 100;\n}\n".to_string(),
            RATE,
            &[],
        ),
        edit(
            "a signature change with a descendant",
            "app/Money.sharp",
            MONEY.replace("int amount()", "int amount(int scale = 1)"),
            RATE,
            &["app/Cash.sharp", "app/Order.sharp"],
        ),
        edit(
            "a parent gaining a method",
            "app/Money.sharp",
            MONEY.replace("    public int amount()", "    public int fee()\n    {\n        return 0;\n    }\n\n    public int amount()"),
            RATE,
            &["app/Cash.sharp"],
        ),
        edit("a constant change", "app/Money.sharp", MONEY.replace("= 100", "= 1000"), RATE, &["app/Rates.sharp"]),
        edit(
            "a PHP dependency's signature change",
            "lib/Rate.php",
            MONEY.to_string(),
            &RATE.replace("percent(): int", "percent(int $scale = 1): int"),
            &["app/Order.sharp"],
        ),
        Edit {
            name: "a removed class",
            edited: "app/Money.sharp",
            money: MONEY.to_string(),
            rate: RATE.to_string(),
            deleted: true,
            reaches: &["app/Cash.sharp", "app/Order.sharp", "app/Rates.sharp"],
        },
    ]
}

#[test]
fn the_files_whose_inputs_name_an_edited_file_hold_every_file_the_edit_reaches_and_the_warm_path_rechecks() {
    let base = shop_project(&shop(MONEY, RATE));
    let mut service = analyzed(&base);
    let compiled = compile(&mut service, empty_stamp);

    for edit in edits() {
        let naming: HashSet<&str> = compiled
            .iter()
            .filter(|(_, compilation)| {
                matches!(compilation, Compilation::Accepted(made) if input_paths(&made.inputs).iter().any(|path| path == edit.edited))
            })
            .map(|(name, _)| name.as_str())
            .collect();

        let mut files = shop(&edit.money, &edit.rate);
        if edit.deleted {
            files.retain(|(name, _)| *name != edit.edited);
        }
        let edited = shop_project(&files);

        let mut fresh = analyzed(&edited);
        let fresh_compiled = compile(&mut fresh, empty_stamp);
        let changed = |name: &str| match (compiled.get(name), fresh_compiled.get(name)) {
            (Some(Compilation::Refused(before)), Some(Compilation::Refused(after))) => {
                messages(before) != messages(after)
            }
            (Some(Compilation::Accepted(before)), Some(Compilation::Accepted(after))) => {
                compiled_key(&before.code) != compiled_key(&after.code)
            }
            (_, None) => false,
            _ => true,
        };
        let changed = compiled.keys().map(String::as_str).filter(|name| *name != edit.edited && changed(name));
        for reached in edit.reaches.iter().copied().chain(changed) {
            assert!(naming.contains(reached), "{}: {reached} does not name {}: {naming:?}", edit.name, edit.edited);
        }

        // Deleting a file removes the class it declares, and the warm path then runs a full analysis, which
        // rechecks every file.
        if edit.deleted {
            continue;
        }

        let mut warm = analyzed(&base);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let database = warm.database();
        for file_id in &warm.work().analyzed_files {
            let name =
                String::from_utf8_lossy(&database.get(file_id).expect("an analyzed file exists").name).into_owned();
            if name != edit.edited && Path::new(&name).extension().is_some_and(|extension| extension == "sharp") {
                assert!(
                    naming.contains(name.as_str()),
                    "{}: the warm path rechecks {name}, which does not name {}",
                    edit.name,
                    edit.edited
                );
            }
        }
    }
}

/// Each edit compiles the same after the warm path as after a full analysis, in a one-off compile and under
/// `mago analyze --watch`, which analyzes with `diff`. A body edit leaves every other class unanalyzed, and the
/// compile still types each of their expressions.
#[test]
fn a_compile_after_each_edit_matches_a_clean_compile() {
    let base = shop_project(&shop(MONEY, RATE));

    for diff in [false, true] {
        for edit in edits() {
            let mut files = shop(&edit.money, &edit.rate);
            if edit.deleted {
                files.retain(|(name, _)| *name != edit.edited);
            }
            let edited = shop_project(&files);

            let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

            assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled), "diff {diff}: {}", edit.name);
        }
    }
}

/// A compile after a full analysis that kept what it gave the lowering of each PHP# file lowers each file from it,
/// analyzing none again, and writes the bytes and refuses the files a compile that analyzes each file again does.
#[test]
fn a_compile_lowers_each_file_from_the_analysis_before_it_as_analyzing_the_file_again_lowers_it() {
    let generated = generated_project(40, 11);
    let fixtures = [
        shop_project(&shop(MONEY, RATE)),
        shop_project(&headers()),
        shop_project(&bounds()),
        shop_project(&constants()),
        project(&[(TEXT_PATH, TEXT), ("app/Title.sharp", TITLE)]),
        project(&generated.iter().map(|(name, contents)| (name.as_str(), contents.as_str())).collect::<Vec<_>>()),
    ];

    for database in &fixtures {
        let mut from_analysis = analyzed_for_lowering(database);
        let mut analyzing_again = analyzed(database);
        let lowered = compile(&mut from_analysis, empty_stamp);
        let lowered_again = compile(&mut analyzing_again, empty_stamp);

        assert_eq!(whole(&lowered), whole(&lowered_again));
        assert_eq!(analyzed_to_lower(&from_analysis), BTreeSet::new());
        assert_eq!(
            analyzed_to_lower(&analyzing_again),
            lowered
                .iter()
                .filter(|(_, compilation)| matches!(compilation, Compilation::Accepted(_)))
                .map(|(name, _)| name.clone())
                .collect::<BTreeSet<_>>()
        );
    }
}

/// An incremental analysis keeps what it gave the lowering of each file it analyzes, so the compile after it analyzes
/// only the other files it lowers, and writes what a clean compile writes.
#[test]
fn a_compile_after_an_incremental_analysis_lowers_each_file_it_analyzed_from_that_analysis() {
    let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
    let mut warm = analyzed_for_lowering(&shop_project(&shop(MONEY, RATE)));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    let warm_compiled = compile(&mut warm, empty_stamp);

    assert_eq!(
        analyzed_to_lower(&warm),
        BTreeSet::from(
            ["app/Cash.sharp", "app/Order.sharp", "app/Rates.sharp", "app/Stubs/Shop.sharp", "app/Unrelated.sharp",]
                .map(str::to_owned)
        )
    );
    assert_eq!(whole(&warm_compiled), whole(&compile(&mut analyzed_for_lowering(&edited), empty_stamp)));
}

/// An edit that reaches one of a file's two methods leaves the file's compiled bytes a first build's.
#[test]
fn a_compile_after_an_edit_that_reaches_one_method_of_a_file_compiles_it_as_a_first_build_does() {
    let caller = "namespace App;\n\npublic class Till\n{\n    public int owed(Money money)\n    {\n        return money.amount();\n    }\n\n    public int fee()\n    {\n        return 2;\n    }\n}\n";
    let money = MONEY.replace("amount()", "amount(int by = 0)");
    let before = project(&[("app/Money.sharp", MONEY), ("app/Till.sharp", caller)]);
    let edited = project(&[("app/Money.sharp", money.as_str()), ("app/Till.sharp", caller)]);
    let mut warm = analyzed_for_lowering(&before);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    let warm_compiled = compile(&mut warm, empty_stamp);

    assert_eq!(whole(&warm_compiled), whole(&compile(&mut analyzed_for_lowering(&edited), empty_stamp)));
}

/// [`compile_keeping_checked`], and the text of each translation the compile handed the law checker, in order.
fn checked_texts(
    service: &mut IncrementalAnalysisService,
    last: CompiledFiles,
    previous: &BTreeMap<String, Compilation>,
) -> (BTreeMap<String, Compilation>, CompiledFiles, Vec<String>) {
    let mut handed = Vec::new();
    let (compiled, kept, _) = compile_keeping_checked(
        service,
        last,
        previous,
        empty_stamp,
        |_| false,
        |translations, _, _| {
            handed.extend(translations.iter().map(|translation| format!("{translation:?}")));
            Ok(HashMap::default())
        },
    );
    handed.sort();

    (compiled, kept, handed)
}

/// A compile after an edit of a file a law reaches gives the checker what a first build gives it, and analyzes no file
/// again to translate one whose compiled code it kept.
#[test]
fn a_compile_gives_the_law_checker_the_kept_text_of_each_file_it_kept() {
    let money = "namespace App.Shared;\n\npublic class Money\n{\n    public static int kept(int a) => Digits.keep(a);\n\n    law keeps(int a) => Money.kept(a) == a;\n}\n";
    let digits = "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n}\n";
    let longer = digits.replace("=> a;", "=> a + 0;");
    let before = project(&[("app/Shared/Money.sharp", money), ("app/Shared/Digits.sharp", digits)]);
    let edited = project(&[("app/Shared/Money.sharp", money), ("app/Shared/Digits.sharp", longer.as_str())]);
    let mut warm = analyzed_for_lowering(&before);
    let (compiled, kept, _) = checked_texts(&mut warm, CompiledFiles::default(), &BTreeMap::new());
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (_, _, warm_handed) = checked_texts(&mut warm, kept, &compiled);

    assert_eq!(analyzed_to_lower(&warm), BTreeSet::new());
    let mut first = analyzed_for_lowering(&edited);
    assert_eq!(warm_handed, checked_texts(&mut first, CompiledFiles::default(), &BTreeMap::new()).2);
}

/// A kept text holds only while the walk answers what its translation asked the same, so an edit of another file that
/// changes an answer translates the file again, and the checker gets what a first build gives it.
#[test]
fn a_compile_translates_again_a_file_whose_translation_asked_what_an_edit_changed() {
    let shape = "namespace App;\n\npublic sealed interface Shape\n{\n    int sides();\n}\n";
    let square = "namespace App;\n\npublic class Square : Shape\n{\n    public int sides() => 4;\n}\n";
    let triangle = square.replace("Square", "Triangle").replace("=> 4;", "=> 3;");
    let shapes = "namespace App;\n\npublic class Shapes\n{\n    public static int count(Shape shape) => shape.sides();\n\n    law counts(Shape shape) => Shapes.count(shape) == shape.sides();\n}\n";
    let implementers: [&[(&str, &str)]; 2] = [
        &[("app/Shape.sharp", shape), ("app/Square.sharp", square), ("app/Shapes.sharp", shapes)],
        &[
            ("app/Shape.sharp", shape),
            ("app/Square.sharp", square),
            ("app/Shapes.sharp", shapes),
            ("app/Triangle.sharp", &triangle),
        ],
    ];

    let money = "namespace App;\n\npublic class Money\n{\n    public Money(public int cents { get; }) { }\n}\n";
    let checked_money = money.replace("{ get; })", "{ get; }) when cents >= 0");
    let till = "namespace App;\n\npublic class Till\n{\n    public static int of(Money money) => money.cents;\n\n    law reads(Money money) => Till.of(money) == money.cents;\n}\n";
    let conditions: [&[(&str, &str)]; 2] = [
        &[("app/Money.sharp", money), ("app/Till.sharp", till)],
        &[("app/Money.sharp", &checked_money), ("app/Till.sharp", till)],
    ];

    let kept = "namespace App;\n\npublic class Kept\n{\n    public static int? of(int a) => Digits.keep(a);\n\n    law keeps(int a) => Kept.of(a) == a;\n}\n";
    let digits = "namespace App;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n}\n";
    let nullable = digits.replace("static int keep", "static int? keep");
    let returns: [&[(&str, &str)]; 2] = [
        &[("app/Kept.sharp", kept), ("app/Digits.sharp", digits)],
        &[("app/Kept.sharp", kept), ("app/Digits.sharp", &nullable)],
    ];

    for [before, after] in [implementers, conditions, returns] {
        let (before, edited) = (project(before), project(after));
        let mut warm = analyzed_for_lowering(&before);
        let (compiled, kept, first_handed) = checked_texts(&mut warm, CompiledFiles::default(), &BTreeMap::new());
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let (_, _, warm_handed) = checked_texts(&mut warm, kept, &compiled);

        let mut first = analyzed_for_lowering(&edited);
        let edited_handed = checked_texts(&mut first, CompiledFiles::default(), &BTreeMap::new()).2;
        assert_ne!(first_handed, edited_handed, "the edit changes a text: {after:?}");
        assert_eq!(warm_handed, edited_handed, "{after:?}");
    }
}

/// An edit of a method's signature asks only the method of another file that calls it, and finds what a first build does.
#[test]
fn an_edit_of_a_signature_asks_only_the_method_that_reads_it() {
    let caller = "namespace App;\n\npublic class Till\n{\n    public int owed(Money money)\n    {\n        return money.amount();\n    }\n\n    public int fee()\n    {\n        return 2;\n    }\n}\n";
    let money = MONEY.replace("public int amount()", "public string amount()").replace("return 1;", "return \"1\";");
    let before = project(&[("app/Money.sharp", MONEY), ("app/Till.sharp", caller)]);
    let edited = project(&[("app/Money.sharp", money.as_str()), ("app/Till.sharp", caller)]);
    let mut warm = analyzed_for_lowering(&before);
    warm.update_database(edited.read_only());
    let warm_result = warm.analyze_incremental(None).expect("the warm path runs");

    let asked: Vec<(String, String)> =
        warm.work().asked_methods.iter().map(|(class, method)| (class.to_string(), method.to_string())).collect();
    assert_eq!(asked, vec![("App\\Till".to_string(), "owed".to_string())]);
    let mut first = analyzed_for_lowering(&before);
    first.update_database(edited.read_only());
    assert_eq!(messages(&warm_result.issues), messages(&first.analyze().expect("the analysis runs").issues));

    // The method it asked stays one the next edit reaches, and the one it passed over keeps what it read.
    warm.update_database(before.read_only());
    let undone = warm.analyze_incremental(None).expect("the warm path runs");
    assert_eq!(warm.work().asked_methods.len(), 1);
    assert_eq!(messages(&undone.issues), Vec::<String>::new());
}

/// A constructor's new signature changes the constructor alone: of a file that imports its class, only the methods that
/// create it are asked, and each edit finds what a first build does, in the module that binds the class too.
#[test]
fn an_edit_of_a_constructor_asks_only_the_methods_that_create_its_class() {
    let money = |constructor: &str, more: &str| {
        format!("namespace App;\n\npublic class Money\n{{\n    public Money({constructor}) {{ }}\n{more}}}\n")
    };
    let till = "namespace App.Shop;\n\nimport App.Money;\n\npublic class Till\n{\n    public Money make() => new Money(1);\n\n    public int fee() => 2;\n}\n";
    let reader = "namespace App.Shop;\n\nimport App.Money;\n\npublic class Reader\n{\n    public int seed(Money money) => money.seed;\n\n    public int fee() => 2;\n}\n";
    let bound = "namespace App;\n\nimport App.Money;\n\nmodule\n{\n    transient Money = Money;\n}\n";
    let cash = "namespace App;\n\npublic class Purse\n{\n    public Cash fill() => new Cash(1);\n}\n";
    let behavior = |constructor: &str| {
        format!(
            "namespace App;\n\nimport Sharp.Behavior;\n\npublic class Trimmed : Behavior<string>\n{{\n    public Trimmed({constructor}) {{ }}\n\n    public string get(string value) => value;\n\n    public string set(string value) => value.trim();\n}}\n"
        )
    };
    let labelled = "namespace App.Shop;\n\nimport App.Trimmed;\n\npublic class Label\n{\n    public string text { get; set; } via Trimmed = \"\";\n}\n";
    let attribute = |constructor: &str| {
        format!(
            "namespace App;\n\n[Attribute]\npublic class Sampled\n{{\n    public Sampled({constructor}) {{ }}\n}}\n"
        )
    };
    let tagged = "namespace App.Shop;\n\nimport App.Sampled;\n\n[Sampled(2)]\npublic class Tagged\n{\n}\n";
    let database = |money: &str, trimmed: &str, sampled: &str| {
        project(&[
            ("app/Trimmed.sharp", trimmed),
            ("app/Shop/Label.sharp", labelled),
            ("app/Sampled.sharp", sampled),
            ("app/Shop/Tagged.sharp", tagged),
            ("app/Money.sharp", money),
            ("app/Shop/Till.sharp", till),
            ("app/Shop/Reader.sharp", reader),
            ("app/Module.sharp", bound),
            ("app/Cash.sharp", CASH),
            ("app/Purse.sharp", cash),
        ])
    };

    let before = money("public int seed { get; } = 1", "");
    let (trimmed, sampled) = (behavior(""), attribute("public int rate { get; } = 1"));
    let edits = [
        // A parameter more, which each caller and the module lack.
        money("public int seed { get; } = 1, int extra", ""),
        // A parameter with a default more, which changes no caller.
        money("public int seed { get; } = 1, int extra = 2", ""),
        // A promoted parameter's type, which its property's readers read.
        money("public string seed { get; } = \"1\"", ""),
        // A member more, which every file that imports the class reads.
        money("public int seed { get; } = 1", "\n    public int doubled() => 2;\n"),
    ];
    let mut states: Vec<[String; 3]> = edits.map(|money| [money, trimmed.clone(), sampled.clone()]).into();
    // A behavior's constructor, which the property creates with no arguments, and an attribute's.
    states.push([before.clone(), behavior("int size"), sampled.clone()]);
    states.push([before.clone(), trimmed.clone(), attribute("public string rate { get; } = \"1\"")]);
    let unedited = [before, trimmed, sampled];
    let mut warm = analyzed_for_lowering(&database(&unedited[0], &unedited[1], &unedited[2]));
    let mut asked_by_edit = Vec::new();
    for edited in &states {
        for source in [edited, &unedited] {
            let edit = database(&source[0], &source[1], &source[2]);
            warm.update_database(edit.read_only());
            let found = messages(&warm.analyze_incremental(None).expect("the warm path runs").issues);
            let mut asked: Vec<String> =
                warm.work().asked_methods.iter().map(|(class, method)| format!("{class}.{method}")).collect();
            asked.sort_unstable();
            asked_by_edit.push(asked);
            let mut first = analyzed_for_lowering(&edit);
            assert_eq!(found, messages(&first.analyze().expect("the analysis runs").issues), "after {source:?}");
        }
    }
    assert_eq!(asked_by_edit[0], ["App\\Shop\\Till.make"]);
    assert_eq!(asked_by_edit[2], ["App\\Shop\\Till.make"]);
}

/// Each edit of a method's signature asks the methods that read the method, and finds and compiles what a first build
/// does.
#[test]
fn an_edit_of_a_method_asks_only_the_methods_that_read_it() {
    let money = |method: &str| {
        format!(
            "namespace App;\n\npublic open class Money\n{{\n    public int seed {{ get; }} = 1;\n\n{method}\n\n    public int fee() => 2;\n}}\n"
        )
    };
    let till = "namespace App.Shop;\n\nimport App.Money;\n\npublic class Till\n{\n    public int make(Money money) => money.cents();\n\n    public int fee() => 2;\n}\n";
    let reader = "namespace App.Shop;\n\nimport App.Money;\n\npublic class Reader\n{\n    public int seed(Money money) => money.seed;\n\n    public int fee() => 2;\n}\n";
    let coin =
        "namespace App;\n\npublic class Coin : Money\n{\n    public int twice() => this.cents() + this.cents();\n}\n";
    let purse = "namespace App.Shop;\n\nimport App.Coin;\n\npublic class Purse\n{\n    public int fill(Coin coin) => coin.cents();\n}\n";
    let database = |money: &str| {
        project(&[
            ("app/Money.sharp", money),
            ("app/Coin.sharp", coin),
            ("app/Shop/Till.sharp", till),
            ("app/Shop/Reader.sharp", reader),
            ("app/Shop/Purse.sharp", purse),
        ])
    };

    let unedited = money("    public virtual int cents() => 1;");
    let edits = [
        // Its return type, its parameters, its name, its visibility, `static`, and the method itself.
        money("    public virtual string cents() => \"1\";"),
        money("    public virtual int cents(int extra) => extra;"),
        money("    public virtual int cents(int extra = 1) => extra;"),
        money("    public virtual int pence() => 1;"),
        money("    private int cents() => 1;"),
        money("    public static int cents() => 1;"),
        money("    public int cents() => 1;"),
        money(""),
    ];
    let base = database(&unedited);
    let mut warm = analyzed_for_lowering(&base);
    let (mut held, mut last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let mut asked_by_edit = Vec::new();
    for edited in &edits {
        for source in [edited, &unedited] {
            let edit = database(source);
            warm.update_database(edit.read_only());
            let found = messages(&warm.analyze_incremental(None).expect("the warm path runs").issues);
            let mut asked: Vec<String> =
                warm.work().asked_methods.iter().map(|(class, method)| format!("{class}.{method}")).collect();
            asked.sort_unstable();
            asked_by_edit.push(asked);
            let mut first = analyzed_for_lowering(&edit);
            assert_eq!(found, messages(&first.analyze().expect("the analysis runs").issues), "after {source:?}");
            let (compiled, record, _) = compile_keeping(&mut warm, last, &held, database_stamp(&edit), |_| true);
            last = record;
            for (name, compilation) in compiled {
                if !matches!(compilation, Compilation::Kept) {
                    held.insert(name, compilation);
                }
            }
            for (name, compilation) in compile(&mut first, database_stamp(&edit)) {
                let code = |compilation: Option<&Compilation>| match compilation {
                    Some(Compilation::Accepted(made)) => Some(made.code.clone()),
                    _ => None,
                };
                // A file an error refuses has no compiled file in either build.
                if let Some(first_code) = code(Some(&compilation)) {
                    assert_eq!(code(held.get(&name)), Some(first_code), "{name} after {source:?}");
                }
            }
        }
    }
    // `Coin` and `Purse` are analyzed whole, since the method comes to them from `Money`, and `Reader` not at all.
    assert_eq!(asked_by_edit[0], ["App\\Shop\\Till.make"]);
}

/// A file that creates a class takes from its constructor only the parameters its calls fill, so an edit of another
/// parameter keeps its compiled file, and every edit gives the compiled files a first build gives.
#[test]
fn an_edit_of_a_constructor_compiles_again_only_the_files_its_change_reaches() {
    let money = |parameters: &str| {
        format!("namespace App;\n\npublic open class Money\n{{\n    public Money({parameters}) {{ }}\n}}\n")
    };
    let tag = |parameters: &str| {
        format!(
            "namespace App;\n\nimport Attribute;\n\n[Attribute]\npublic class Tag\n{{\n    public Tag({parameters}) {{ }}\n}}\n"
        )
    };
    let creator = |name: &str, arguments: &str| {
        format!(
            "namespace App.Shop;\n\nimport App.Money;\n\npublic class {name}\n{{\n    public Money make() => new Money({arguments});\n}}\n"
        )
    };
    let till = creator("Till", "1");
    let named = creator("Named", "cents: 1");
    let coin = "namespace App;\n\npublic class Coin : Money\n{\n    public Coin() : super(1) { }\n\n    public Money make() => new Money(2);\n}\n";
    let tagged = "namespace App.Shop;\n\nimport App.Tag;\n\n[Tag(1)]\npublic class Tagged\n{\n}\n";
    let database = |parameters: &str| {
        let (money, tag) = (money(parameters), tag(parameters));
        project(&[
            ("app/Money.sharp", money.as_str()),
            ("app/Tag.sharp", tag.as_str()),
            ("app/Coin.sharp", coin),
            ("app/Shop/Tagged.sharp", tagged),
            ("app/Shop/Till.sharp", till.as_str()),
            ("app/Shop/Named.sharp", named.as_str()),
        ])
    };

    let unedited = "int cents, int scale = 1";
    let edits = [
        // A parameter with a default no call fills: added, and its type changed.
        "int cents, int scale = 1, int extra = 0",
        "int cents, float scale = 1.0",
        // The parameter the calls fill: its type, and its name.
        "float cents, int scale = 1",
        "int amount, int scale = 1",
        // A parameter that takes the caller's position.
        "int cents, int scale = 1, Position at = Position.current()",
    ];
    let base = database(unedited);
    let mut warm = analyzed_for_lowering(&base);
    let (mut held, mut last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let mut kept_by_edit = Vec::new();
    for edited in &edits {
        for source in [*edited, unedited] {
            let edit = database(source);
            warm.update_database(edit.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let (compiled, record, _) = compile_keeping(&mut warm, last, &held, database_stamp(&edit), |_| true);
            last = record;
            let mut kept = Vec::new();
            for (name, compilation) in compiled {
                if matches!(compilation, Compilation::Kept) {
                    kept.push(name);
                } else {
                    held.insert(name, compilation);
                }
            }
            kept.sort_unstable();
            kept_by_edit.push(kept);
            for (name, compilation) in compile(&mut analyzed_for_lowering(&edit), database_stamp(&edit)) {
                // A file an error refuses has no compiled file in either build.
                if let Compilation::Accepted(first) = compilation {
                    let code = match held.get(&name) {
                        Some(Compilation::Accepted(made)) => Some(&made.code),
                        _ => None,
                    };
                    assert_eq!(code, Some(&first.code), "{name} after {source:?}");
                }
            }
        }
    }
    // The added parameter leaves each file that only creates the class or carries it as an attribute. `Coin` calls the constructor as its parent.
    assert_eq!(kept_by_edit[0], ["app/Shop/Named.sharp", "app/Shop/Tagged.sharp", "app/Shop/Till.sharp"]);
}

/// Each edit of a constructor that changes what code reads, which never creates the class, finds what a first build does.
#[test]
fn an_edit_of_a_constructor_reaches_each_read_of_it() {
    let line = |parameters: &str| {
        format!("namespace App;\n\npublic class Line\n{{\n    public Line({parameters}) {{ }}\n}}\n")
    };
    let reads = "namespace App;\n\npublic class Reads\n{\n    public Line got(Map<string, Any?> input) => Line.parse(input).unwrap();\n}\n";
    let money = |condition: &str| {
        format!(
            "namespace App;\n\npublic class Money\n{{\n    public Money(public int amount {{ get; }}){condition} {{ }}\n}}\n"
        )
    };
    let till = "namespace App;\n\npublic class Till\n{\n    public static int need(int cents) when cents >= 0 => cents;\n\n    public int spend(Money money) => Till.need(money.amount);\n}\n";
    let order = |parameters: &str| {
        format!("namespace App;\n\npublic class OrderRoute\n{{\n    public OrderRoute({parameters}) {{ }}\n}}\n")
    };
    let web = "namespace App;\n\nimport Sharp.Net.RoutePath;\nimport Sharp.Net.Routes;\n\npublic class Web\n{\n    public void show() { }\n\n    public void map(Routes routes, RoutePath<OrderRoute> path)\n    {\n        routes.get(path, this.show, defaults: [\"page\": 2]);\n    }\n}\n";
    let route_path = "namespace Sharp.Net;\n\npublic class RoutePath<TRoute>\n{\n}\n";
    let mapper = "namespace Sharp.Net;\n\npublic class Routes\n{\n    public void get<TRoute>(RoutePath<TRoute> path, Function<void()> handler, Map<string, int>? defaults = null) { }\n}\n";
    let note = |body: &str| {
        format!(
            "namespace App;\n\npublic class Note\n{{\n    public required string text {{ get; init; }}\n\n    public Note(string start = \"\") {{ {body}}}\n\n    public Note.blank() : this() {{ }}\n}}\n"
        )
    };
    let writer = "namespace App;\n\npublic class Writer\n{\n    public Note make() => new Note.blank() { };\n}\n";
    let database = |source: &[String; 4]| {
        project(&[
            ("app/Line.sharp", source[0].as_str()),
            ("app/Reads.sharp", reads),
            ("app/Money.sharp", source[1].as_str()),
            ("app/Till.sharp", till),
            ("app/OrderRoute.sharp", source[2].as_str()),
            ("app/Web.sharp", web),
            ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Net/RoutePath.sharp", route_path),
            ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Net/Routes.sharp", mapper),
            ("app/Note.sharp", source[3].as_str()),
            ("app/Writer.sharp", writer),
        ])
    };

    let unedited = [
        line("public string sku { get; }"),
        money(" when amount >= 0"),
        order("int page = 1"),
        note("this.text = start; "),
    ];
    let edits = [
        (0, line("public string sku { get; }, Function<void()> done")),
        (1, money("")),
        (2, order("int size = 1")),
        (3, note("")),
    ];
    let mut warm = analyzed_for_lowering(&database(&unedited));
    let mut missed: Vec<(usize, Vec<String>, Vec<String>)> = Vec::new();
    for (at, edited) in edits {
        let mut states = unedited.clone();
        states[at] = edited;
        for source in [&states, &unedited] {
            let edit = database(source);
            warm.update_database(edit.read_only());
            let found = messages(&warm.analyze_incremental(None).expect("the warm path runs").issues);
            let first = messages(&analyzed_for_lowering(&edit).analyze().expect("the analysis runs").issues);
            if found != first {
                let lacking: Vec<String> = first.iter().filter(|message| !found.contains(message)).cloned().collect();
                let stale: Vec<String> = found.iter().filter(|message| !first.contains(message)).cloned().collect();
                missed.push((at, lacking, stale));
            }
        }
    }
    assert_eq!(missed, Vec::new());
}

/// The compiled files and the [`CompiledFiles`] of a compile of `service` that keeps each file `last` and
/// `previous`, the compiled files of the last compile by name, hold whose key holds, and the name of each file whose
/// compiled file it read. `intact` tells it which compiled files are the ones `previous` holds.
fn compile_keeping(
    service: &mut IncrementalAnalysisService,
    last: CompiledFiles,
    previous: &BTreeMap<String, Compilation>,
    stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
    intact: impl FnMut(&File) -> bool,
) -> (BTreeMap<String, Compilation>, CompiledFiles, BTreeSet<String>) {
    compile_keeping_checked(service, last, previous, stamp, intact, proved)
}

/// What [`compile_keeping`] gives, with `check` checking the laws.
fn compile_keeping_checked(
    service: &mut IncrementalAnalysisService,
    last: CompiledFiles,
    previous: &BTreeMap<String, Compilation>,
    stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
    mut intact: impl FnMut(&File) -> bool,
    check: impl FnOnce(Vec<Arc<Translation>>, &Reach, &HashSet<FileId>) -> std::io::Result<HashMap<FileId, IssueCollection>>,
) -> (BTreeMap<String, Compilation>, CompiledFiles, BTreeSet<String>) {
    let asked = std::sync::Mutex::new(BTreeSet::new());
    let compiled = |file: &File| {
        let name = String::from_utf8_lossy(&file.name).into_owned();
        let bytes = match previous.get(&name) {
            Some(Compilation::Accepted(made)) => Some(made.code.clone()),
            _ => None,
        };
        asked.lock().unwrap().insert(name);
        Ok(bytes)
    };
    let folder = Folder { last, compiled: &compiled, intact: &mut intact, write: &unwritten };
    let (compiled, kept) =
        service.compile(folder, stamp, check, &Library::default(), |issues| issues).expect("the compile runs");
    let database = service.database();
    let compiled = stamped(compiled, &kept)
        .into_iter()
        .map(|(file_id, compilation)| {
            (
                String::from_utf8_lossy(&database.get(&file_id).expect("a compiled file exists").name).into_owned(),
                compilation,
            )
        })
        .collect();

    (compiled, kept, asked.into_inner().unwrap())
}

/// A compile after one that refused a file for its errors, and a law that reaches it, checks no law again and
/// refuses both with the messages the last compile gave, while nothing changed, as a clean compile does.
#[test]
fn a_compile_after_no_change_checks_no_law_again_and_keeps_each_refusal() {
    let database = project(&[
        ("app/Bag.sharp", "namespace App;\n\npublic class Bag\n{\n    public int count() => \"one\";\n}\n"),
        (
            "app/Shelf.sharp",
            "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
        ),
        ("app/Order.sharp", ORDER),
    ]);
    let checked = std::cell::RefCell::new(Vec::new());
    let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
        checked.borrow_mut().push(translations.len());
        Ok(refusals(&translations, errored))
    };
    let mut service = analyzed(&database);
    let (first, last, _) = compile_keeping_checked(
        &mut service,
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
        check,
    );
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    service.analyze_incremental(None).expect("the warm path runs");

    let (second, _, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

    let refused = |compiled: &BTreeMap<String, Compilation>| {
        ["app/Bag.sharp", "app/Shelf.sharp"].map(|name| match compiled.get(name) {
            Some(Compilation::Refused(issues)) => messages(issues),
            other => panic!("{name} is not refused: {other:?}"),
        })
    };
    assert_eq!(refused(&second), refused(&first));
    assert_eq!(checked.into_inner()[1], 0, "the second compile checks a law again");
}

/// A compile after an edit of a file no law reaches reads none of the standard library codex's translations, which
/// only a law checked again takes, so it compiles and keeps each refusal from a codex whose translations are damaged,
/// and a compile after an edit of a file a law reaches returns the damaged-codex error.
#[test]
fn a_compile_whose_edit_no_law_reaches_reads_no_codex_translation() {
    let files = |count: &str, extra: &str| {
        project(&[
            (
                "app/Bag.sharp",
                &format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
            ),
            (
                "app/Shelf.sharp",
                "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
            ),
            ("app/Order.sharp", &ORDER.replace("extra + 1", extra)),
        ])
    };
    let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
        Ok(refusals(&translations, errored))
    };
    let library = project(&[(
        "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part0.sharp",
        "namespace Sharp;\n\npublic class Part0\n{\n    public static int value() => 0;\n}\n",
    )]);
    let bytes = analyzed(&library)
        .library_codex(|issues| issues)
        .expect("the library compiles")
        .encode("1.2.3", [0; 16])
        .expect("the codex encodes");
    let codex = |bytes: &[u8]| Arc::new(LibraryCodex::decode(bytes, "1.2.3").expect("the codex decodes").0);
    let mut service = IncrementalAnalysisService::new(
        files("\"one\"", "extra + 1").read_only(),
        prelude,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .recording_work()
    .with_library(Some(codex(&bytes)));
    service.analyze().expect("the analysis runs");
    let (first, last, _) = compile_keeping_checked(
        &mut service,
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
        check,
    );
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    let mut service = service.with_library(Some(codex(&bytes[..bytes.len() - 3])));
    service.update_database(files("\"one\"", "extra + 2").read_only());
    service.analyze_incremental(None).expect("the warm path runs");

    let (second, last, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

    let refused = |compiled: &BTreeMap<String, Compilation>| {
        ["app/Bag.sharp", "app/Shelf.sharp"].map(|name| match compiled.get(name) {
            Some(Compilation::Refused(issues)) => messages(issues),
            other => panic!("{name} is not refused: {other:?}"),
        })
    };
    assert_eq!(refused(&second), refused(&first));
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    service.update_database(files("1", "extra + 2").read_only());
    service.analyze_incremental(None).expect("the warm path runs");
    let compiled = |_: &File| Ok::<Option<Vec<u8>>, DatabaseError>(None);
    let mut intact = |_: &File| false;
    let folder = Folder { last, compiled: &compiled, intact: &mut intact, write: &unwritten };

    let Err(OrchestratorError::General(message)) =
        service.compile(folder, empty_stamp, check, &Library::default(), |issues| issues)
    else {
        panic!("a compile after an edit a law reaches reads no translation of the damaged codex");
    };
    assert!(message.contains("codex is damaged"), "{message}");
}

/// Once an edit fixes the file whose errors refused it and the law that reaches it, a compile after the one that
/// refused both lowers the file and checks the law again, and gives what a clean compile of the edited files gives.
#[test]
fn a_compile_after_an_edit_that_fixes_a_refused_file_gives_what_a_clean_compile_gives() {
    let files = |count: &str| {
        project(&[
            (
                "app/Bag.sharp",
                &format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
            ),
            (
                "app/Shelf.sharp",
                "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
            ),
            ("app/Order.sharp", ORDER),
        ])
    };
    let check = |translations: Vec<Arc<Translation>>, _: &Reach, errored: &HashSet<FileId>| {
        Ok(refusals(&translations, errored))
    };
    let edited = files("1");
    let mut service = analyzed(&files("\"one\""));
    let (first, last, _) = compile_keeping_checked(
        &mut service,
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
        check,
    );
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    service.update_database(edited.read_only());
    service.analyze_incremental(None).expect("the warm path runs");

    let (second, second_files, _) = compile_keeping_checked(&mut service, last, &first, empty_stamp, |_| false, check);

    let (clean, _, _) = compile_keeping_checked(
        &mut analyzed(&edited),
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
        check,
    );
    assert!(matches!(first.get("app/Shelf.sharp"), Some(Compilation::Refused(_))), "{first:?}");
    assert_eq!(standing(&second, &first, &second_files), whole(&clean));
}

/// [`whole`] of `compiled`, where a kept file is the bytes of `previous` it stands as.
fn standing<'compiled>(
    compiled: &'compiled BTreeMap<String, Compilation>,
    previous: &'compiled BTreeMap<String, Compilation>,
    files: &CompiledFiles,
) -> BTreeMap<&'compiled str, Result<Vec<u8>, Vec<String>>> {
    let rows = files.inputs();

    compiled
        .iter()
        .map(|(name, compilation)| {
            let outcome = match compilation {
                Compilation::Accepted(made) => Ok(made_bytes(made)),
                Compilation::Refused(issues) => Err(messages(issues)),
                Compilation::Kept => {
                    let code = accepted(previous, name);
                    let kept = Made { code: code.to_vec(), inputs: stamps_in(&rows, code) };
                    Ok(made_bytes(&kept))
                }
            };
            (name.as_str(), outcome)
        })
        .collect()
}

/// Each compiled file's bytes and the stamps of its inputs, and each refused file's messages.
fn whole(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<Vec<u8>, Vec<String>>> {
    compiled
        .iter()
        .map(|(name, compilation)| {
            let outcome = match compilation {
                Compilation::Accepted(made) => Ok(made_bytes(made)),
                Compilation::Refused(issues) => Err(messages(issues)),
                Compilation::Kept => panic!("{name} was kept unread"),
            };
            (name.as_str(), outcome)
        })
        .collect()
}

/// After each edit, a compile that keeps the compiled file of each file whose key holds writes the bytes a clean
/// compile of the edited project writes, and keeps exactly the files whose key the edit left as it was, so the
/// edited file is lowered again and a file the edit doesn't reach is not.
#[test]
fn a_compile_that_keeps_each_file_whose_key_holds_matches_a_clean_compile_after_each_edit() {
    let base = shop_project(&shop(MONEY, RATE));

    for edit in edits().into_iter().filter(|edit| !edit.deleted) {
        let edited = shop_project(&shop(&edit.money, &edit.rate));
        let mut warm = analyzed(&base);
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        let (kept_compiled, kept_files, kept) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
        let clean = compile(&mut analyzed(&edited), empty_stamp);

        assert_eq!(standing(&kept_compiled, &before, &kept_files), whole(&clean), "{}", edit.name);
        let unchanged: BTreeSet<String> = before
            .iter()
            .filter(|(name, compilation)| match (compilation, clean.get(*name)) {
                (Compilation::Accepted(before), Some(Compilation::Accepted(after))) => {
                    compiled_key(&before.code) == compiled_key(&after.code)
                }
                _ => false,
            })
            .map(|(name, _)| name.clone())
            .collect();
        assert_eq!(kept, unchanged, "{}", edit.name);
        assert!(!kept.contains(edit.edited), "{}", edit.name);
        assert!(kept.contains("app/Unrelated.sharp"), "{}", edit.name);
    }
}

/// A newline appended to one file changes no input any other file's key reads, so the compile after it computes
/// the key of the edited file alone and keeps every other file with its recorded key.
#[test]
fn a_newline_edit_computes_the_key_of_the_edited_file_alone() {
    let base = shop_project(&shop(MONEY, RATE));
    let edited = shop_project(&shop(&format!("{MONEY}\n"), RATE));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    let computed_before = warm.work().current_keys.len();
    let (kept_compiled, kept_files, _) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
    let keys = warm.work().current_keys.len() - computed_before;

    assert_eq!(standing(&kept_compiled, &before, &kept_files), whole(&compile(&mut analyzed(&edited), empty_stamp)));
    assert_eq!(keys, 1, "the compile computes the key of the edited file alone");
}

/// The bytes of the record of `edited`'s compile after `base`'s, which keeps each file whose key holds, the bytes of the
/// record of a clean compile of `edited`, each as the record is written and read back between compiles, and how many
/// of the first record's files hold the bytes they were read from.
fn records_after_an_edit(base: &Database<'static>, edited: &Database<'static>) -> (Vec<u8>, Vec<u8>, usize) {
    let mut warm = analyzed(base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(base), |_| false);
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let kept_before = warm.work().kept_files;
    let (_, kept, _) = compile_keeping(&mut warm, last, &before, database_stamp(edited), |_| true);
    let reused = warm.work().kept_files - kept_before;
    let (_, clean, _) = compile_keeping(
        &mut analyzed(edited),
        CompiledFiles::default(),
        &BTreeMap::new(),
        database_stamp(edited),
        |_| false,
    );

    (
        kept.encode(CHECKER, [0; 16]).expect("the record encodes"),
        clean.encode(CHECKER, [0; 16]).expect("the record encodes"),
        reused,
    )
}

/// A newline appended to one file keeps the bytes of every other file's entry, and the record the edit's compile writes
/// is the one a clean compile of the edited tree writes.
#[test]
fn a_record_written_after_a_newline_edit_encodes_what_a_clean_compile_encodes() {
    let base = shop_project(&shop(MONEY, RATE));
    let edited = shop_project(&shop(&format!("{MONEY}\n"), RATE));

    let (kept, clean, reused) = records_after_an_edit(&base, &edited);

    assert!(kept == clean, "the record after the edit differs from the record of a clean compile");
    assert!(reused > 0, "{reused}");
}

/// A file whose path sorts before every recorded path, and which another file reads, moves the place of every path
/// in the record, so no file keeps its bytes, and the record is the one a clean compile writes.
#[test]
fn a_record_written_after_a_file_whose_path_sorts_first_joins_encodes_what_a_clean_compile_encodes() {
    let rates = RATES.replace("Money.CENTS", "Money.CENTS + Aaa.ONE");
    let first = "namespace App;\n\npublic class Aaa\n{\n    public const int ONE = 1;\n}\n";
    let base = shop_project(&shop(MONEY, RATE));
    let mut files = shop(MONEY, RATE);
    files.iter_mut().find(|(name, _)| *name == "app/Rates.sharp").expect("the shop has Rates").1 = rates;
    files.push(("app/Aaa.sharp", first.to_string()));
    let edited = shop_project(&files);

    let (kept, clean, reused) = records_after_an_edit(&base, &edited);

    assert!(kept == clean, "the record after the edit differs from the record of a clean compile");
    assert_eq!(reused, 0);
}

/// A call that leaves out a library method's last arguments inlines the method's form for that call, which the
/// library names apart from the form of a call that passes them all, as `cased#1`. The compiled file names the form
/// it inlined, so a compile of the unchanged tree keeps it.
#[test]
fn a_compile_of_an_unchanged_tree_keeps_a_file_that_leaves_out_a_library_method_s_last_arguments() {
    let text = "namespace Sharp;\n\nextern global.ucfirst uses none;\nextern global.lcfirst uses none;\n\npublic class Text\n{\n    public static string cased(string text, bool lower = false) => lower ? global.lcfirst(text) : global.ucfirst(text);\n}\n";
    let title = "namespace App;\n\nimport Sharp.Text;\n\npublic class Title\n{\n    public string of(string name)\n    {\n        return Text.cased(name);\n    }\n}\n";
    let database = project(&[(TEXT_PATH, text), ("app/Title.sharp", title)]);
    let mut warm = analyzed(&database);
    let (first, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
    let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
    warm.analyze_incremental(None).expect("the warm path runs");

    let (_, _, kept) = compile_keeping(&mut warm, last, &first, empty_stamp, |_| false);

    let compiled = accepted(&first, "app/Title.sharp");
    assert!(compiled.windows(b"ucfirst".len()).any(|window| window == b"ucfirst"), "the form is inlined");
    assert!(kept.contains("app/Title.sharp"), "{kept:?}");
}

/// `Desk`'s lambda names a function type whose effects come from `Ledger`'s body, two calls away. An edit of that
/// body that changes no effect keeps `Desk`'s key without computing it, and one that gives it an effect computes it.
/// Each compile writes what a clean compile of the edited tree writes.
#[test]
fn a_body_edit_that_changes_no_effect_computes_no_function_type_reader_s_key() {
    let meter = "namespace App;\n\npublic effect abstract class Meter\n{\n    public abstract int now();\n}\n";
    let clerk =
        "namespace App;\n\npublic class Clerk\n{\n    public int count(Meter meter) => new Ledger().tally(meter);\n}\n";
    let ledger = |tally: &str| {
        format!("namespace App;\n\npublic class Ledger\n{{\n    public int tally(Meter meter) => {tally};\n}}\n")
    };
    let desk = "namespace App;\n\npublic class Desk\n{\n    internal Any? counter(Clerk clerk, Meter meter) => () => clerk.count(meter);\n}\n";
    let files = |tally: &str| {
        let ledger = ledger(tally);

        project(&[
            ("app/Meter.sharp", meter),
            ("app/Clerk.sharp", clerk),
            ("app/Ledger.sharp", ledger.as_str()),
            ("app/Desk.sharp", desk),
        ])
    };

    for (base, edit, computed) in [("meter.now() + 1", "1 + meter.now()", false), ("1", "meter.now()", true)] {
        let mut warm = analyzed(&files(base));
        let (before, last, _) =
            compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
        let last = CompiledFiles::decode(&last.encode(CHECKER, [0; 16]).expect("the record encodes"), CHECKER, [0; 16]);
        let edited = files(edit);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");

        let computed_before = warm.work().current_keys.len();
        let (kept_compiled, kept_files, _) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);
        let keys = warm.work().current_keys[computed_before..].to_vec();

        assert_eq!(
            standing(&kept_compiled, &before, &kept_files),
            whole(&compile(&mut analyzed(&edited), empty_stamp)),
            "{edit}"
        );
        assert_eq!(keys.contains(&FileId::new(b"app/Desk.sharp")), computed, "{edit}: {keys:?}");
    }
}

/// The lowering reads the configuration, which no key holds, so the record of another configuration's compile
/// keeps no compiled file, and neither does the record another checker build wrote.
#[test]
fn the_record_of_the_compiled_files_keeps_none_under_another_configuration_or_checker_build() {
    let (_, last, _) = compile_keeping(
        &mut analyzed(&shop_project(&shop(MONEY, RATE))),
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
    );
    let bytes = last.encode(CHECKER, [0; 16]).expect("the record encodes");

    let again = |checker: [u8; 16], configuration: [u8; 16]| {
        CompiledFiles::decode(&bytes, checker, configuration).encode(CHECKER, [0; 16]).expect("the record encodes")
    };
    let empty = CompiledFiles::default().encode(CHECKER, [0; 16]).expect("the record encodes");

    assert_eq!(again(CHECKER, [0; 16]), bytes);
    assert_ne!(bytes, empty);
    assert_eq!(again(CHECKER, [1; 16]), empty);
    assert_eq!(again([1; 16], [0; 16]), empty);
}

/// A vendor file is no input of a compiled file, which `composer.lock` stands for, but a declaration a file reads
/// from it is in the file's key, so a compile after a vendor edit lowers again each file that reads what changed.
#[test]
fn a_compile_after_a_vendor_edit_lowers_again_each_file_that_reads_the_edited_declaration() {
    let base = shop_project(&shop(MONEY, RATE));
    let mut files = shop(MONEY, RATE);
    let (_, tax) = files.iter_mut().find(|(name, _)| *name == "vendor/acme/tax/src/Tax.php").expect("the shop has Tax");
    *tax = TAX.replace("rate(): int", "rate(): float").replace("return 2;", "return 2.5;");
    let edited = shop_project(&files);
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), empty_stamp, |_| false);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    let (after, after_files, kept) = compile_keeping(&mut warm, last, &before, empty_stamp, |_| false);

    assert!(!kept.contains("app/Order.sharp"), "{kept:?}");
    assert!(kept.contains("app/Unrelated.sharp"), "{kept:?}");
    assert_eq!(standing(&after, &before, &after_files), whole(&compile(&mut analyzed(&edited), empty_stamp)));
}

/// An edit of a plain PHP file a PHP# file never reads, as a test of another part of the app, is no input of its
/// compiled file, for the engine's check and for the next compile, which keeps the file without lowering it.
#[test]
fn an_edit_of_a_plain_php_file_a_file_never_reads_leaves_its_compiled_file_current() {
    let test =
        |members: &str| format!("<?php\n\nnamespace Tests\\Api;\n\nfinal class LinkVisibilityTest\n{{\n{members}}}\n");
    let files = |test: &str| project(&[("app/Order.sharp", ORDER), ("tests/api/LinkVisibilityTest.php", test)]);
    let base = files(&test("    public function test(): bool\n    {\n        return true;\n    }\n"));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let inputs = input_paths(accepted_inputs(&before, "app/Order.sharp"));
    assert!(!inputs.iter().any(|input| input.starts_with("tests/")), "{inputs:?}");

    let edited = files(&test(
        "    public function test(): bool\n    {\n        return false;\n    }\n\n    public function other(): int\n    {\n        return 2;\n    }\n",
    ));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, _, kept) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| false);

    assert_eq!(kept, BTreeSet::from(["app/Order.sharp".to_owned()]));
    assert!(matches!(after.get("app/Order.sharp"), Some(Compilation::Kept)), "{after:?}");
}

/// A compile whose caller vouches that each compiled file is the one the last compile wrote keeps a file whose key
/// holds without reading it, whatever stamp its inputs have. Each file then stands as a clean compile of the edited
/// project writes it, its inputs stamped as the generation lists them.
#[test]
fn a_compile_keeps_unread_each_intact_file_whose_inputs_kept_their_stamps() {
    let base = shop_project(&shop(MONEY, RATE));
    let edited = shop_project(&shop(MONEY, &RATE.replace("return 5;", "return 6;")));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    let (after, files, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

    assert!(matches!(after.get("app/Unrelated.sharp"), Some(Compilation::Kept)), "{after:?}");
    assert!(matches!(after.get("app/Order.sharp"), Some(Compilation::Kept)), "{after:?}");
    assert!(!read.contains("app/Unrelated.sharp") && !read.contains("app/Order.sharp"), "{read:?}");
    let clean = compile(&mut analyzed(&edited), database_stamp(&edited));
    let rows = files.inputs();
    let resolved: BTreeMap<String, Compilation> = after
        .into_iter()
        .map(|(name, compilation)| match compilation {
            Compilation::Kept => {
                let code = accepted(&before, &name);
                (name, Compilation::Accepted(Made { code: code.to_vec(), inputs: stamps_in(&rows, code) }))
            }
            compilation => (name, compilation),
        })
        .collect();
    assert_eq!(whole(&engine_view(&resolved)), whole(&engine_view(&clean)));
}

/// A body edit to a file keeps each compiled file that reads its declarations, even when the compile read that file
/// to check its key, so the newest generation's file stands and nothing writes it again.
#[test]
fn a_body_edit_to_a_file_others_read_by_declarations_keeps_their_compiled_files() {
    let base = shop_project(&shop(MONEY, RATE));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);

    let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, _, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| false);

    for name in ["app/Order.sharp", "app/Rates.sharp", "app/Cash.sharp"] {
        assert!(read.contains(name), "{name} is read to check its key: {read:?}");
        assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
    }
}

/// Spec section 27: a body edit to a file leaves unread and unwritten each compiled file that reads its declarations
/// or calls its bodies, which names the hash of those declarations, and a signature edit rewrites it with the new
/// hash.
#[test]
fn a_body_edit_keeps_unread_each_file_that_reads_the_edited_file() {
    let base = shop_project(&shop(MONEY, RATE));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let money = |compiled: &BTreeMap<String, Compilation>, name: &str| {
        inputs(accepted_inputs(compiled, name)).into_iter().find(|input| input.path == b"app/Money.sharp")
    };
    let money_declarations = header(accepted(&before, "app/Money.sharp")).unwrap().declarations_hash;
    assert_ne!(money_declarations, [0; 16]);
    assert_eq!(money(&before, "app/Rates.sharp").map(|input| input.declarations_hash), Some(money_declarations));
    assert_eq!(money(&before, "app/Order.sharp").map(|input| input.declarations_hash), Some(money_declarations));

    let edited = shop_project(&shop(&MONEY.replace("return 1;", "return 2;"), RATE));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, last, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

    assert_eq!(header(accepted(&after, "app/Money.sharp")).unwrap().declarations_hash, money_declarations);
    for name in ["app/Order.sharp", "app/Rates.sharp", "app/Cash.sharp", "app/Unrelated.sharp"] {
        assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
        assert!(!read.contains(name), "{name}: {read:?}");
    }

    let signature = shop_project(&shop(&MONEY.replace("int amount()", "int amount(int scale = 1)"), RATE));
    warm.update_database(signature.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (changed, _, _) = compile_keeping(&mut warm, last, &before, database_stamp(&signature), |_| true);

    let changed_declarations = header(accepted(&changed, "app/Money.sharp")).unwrap().declarations_hash;
    assert_ne!(changed_declarations, money_declarations);
    assert_eq!(money(&changed, "app/Order.sharp").map(|input| input.declarations_hash), Some(changed_declarations));
    // `Rates` reads a constant, and `Cash` declares nothing, so neither reads what changed.
    for name in ["app/Rates.sharp", "app/Cash.sharp", "app/Unrelated.sharp"] {
        assert!(matches!(changed.get(name), Some(Compilation::Kept)), "{name}: {changed:?}");
    }
}

const SHELF: &str = "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n";

/// A body edit to `Bag`, which the law of `Shelf` reaches, builds the input paths of `Bag`, lowered again, and of
/// `Shelf`, which names `Bag`'s stamp. `Unrelated` names no input that changed, so it keeps the inputs its record
/// holds and builds none.
#[test]
fn an_edit_compile_builds_the_input_paths_of_the_edited_file_and_of_each_file_that_names_it_alone() {
    let files = |count: &str| {
        vec![
            (
                "app/Bag.sharp",
                format!("namespace App;\n\npublic class Bag\n{{\n    public int count() => {count};\n}}\n"),
            ),
            ("app/Shelf.sharp", SHELF.to_string()),
            ("app/Unrelated.sharp", UNRELATED.to_string()),
        ]
    };
    let base = shop_project(&files("1"));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let edited = shop_project(&files("2"));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let built_before = warm.work().inputs_built.len();

    let (after, _, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

    assert!(matches!(after.get("app/Unrelated.sharp"), Some(Compilation::Kept)), "{after:?}");
    assert_eq!(
        inputs_built(&warm, built_before),
        BTreeSet::from(["app/Bag.sharp".to_owned(), "app/Shelf.sharp".to_owned()])
    );
}

/// A view joining a project that had none builds the input paths of every file again, so each file lists the file a
/// view of each class's name would be in, which no view's absence made it list before.
#[test]
fn a_view_joining_a_project_with_none_builds_the_input_paths_of_every_file_again() {
    let files = |view: bool| {
        let mut files = vec![
            ("app/Bag.sharp", "namespace App;\n\npublic class Bag\n{\n    public int count() => 1;\n}\n".to_string()),
            ("app/Shelf.sharp", SHELF.to_string()),
        ];
        if view {
            files.push(("app/Card.sharphtml", "<p>Card</p>\n".to_string()));
        }
        files
    };
    let base = shop_project(&files(false));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let joined = shop_project(&files(true));
    warm.update_database(joined.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let built_before = warm.work().inputs_built.len();

    compile_keeping(&mut warm, last, &before, database_stamp(&joined), |_| true);

    let built = inputs_built(&warm, built_before);
    for name in ["app/Bag.sharp", "app/Shelf.sharp"] {
        assert!(built.contains(name), "{name}: {built:?}");
    }
}

/// The project the input and key tests edit, with `module` as the module of `App`, the namespace of every
/// `.sharp` file in it.
fn shop_with_module(module: &str) -> Vec<(&'static str, String)> {
    let mut files = shop(MONEY, RATE);
    files.push(("app/Module.sharp", format!("namespace App;\n\nmodule\n{{\n{module}}}\n")));
    files
}

/// The compilations of a compile of `edited` after a compile of `base`, and the files whose compiled files it read.
fn compiled_after_edit(
    base: &[(&'static str, String)],
    edited: &[(&'static str, String)],
) -> (BTreeMap<String, Compilation>, BTreeMap<String, Compilation>, BTreeSet<String>) {
    let base = shop_project(base);
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let edited = shop_project(edited);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, _, read) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

    (before, after, read)
}

/// A compile leaves the state of each file the recheck before it did not analyze again as the last store holds it,
/// and so does the population of each entry that comes out of it as it was, as a bounded class's and a sealed
/// interface's implementer's do on every population, and of the reference graphs. So the store after a compile of a
/// body edit of `app/Unrelated.sharp` encodes that file's part and the service's state alone again.
#[test]
fn a_store_after_the_compile_of_a_body_edit_encodes_again_only_the_edited_file_s_part() {
    let shop_with_bounds = || {
        let mut files = shop(MONEY, RATE);
        files.extend([
            (
                "app/Box.sharp",
                "namespace App;\n\npublic class Box<T : Money>\n{\n    public Box(public T item { get; })\n    {\n    }\n}\n"
                    .to_string(),
            ),
            (
                "app/Interaction.sharp",
                "namespace App;\n\npublic sealed interface Interaction\n{\n    string name();\n}\n".to_string(),
            ),
            (
                "app/PopupInteraction.sharp",
                "namespace App;\n\npublic class PopupInteraction : Interaction\n{\n    public string name() => \"Popup\";\n}\n"
                    .to_string(),
            ),
        ]);
        files
    };
    let base = shop_project(&shop_with_bounds());
    let mut service = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut service, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    service.persist(b"key", 0, &objects).expect("the state is stored");

    let mut files = shop_with_bounds();
    files.retain(|(name, _)| *name != "app/Unrelated.sharp");
    files.push(("app/Unrelated.sharp", UNRELATED.replace("return 1;", "return 2;")));
    let edited = shop_project(&files);
    service.update_database(edited.read_only());
    service.analyze_incremental(None).expect("the recheck runs");
    compile_keeping(&mut service, last, &before, database_stamp(&edited), |_| true);
    service.persist(b"key", 0, &objects).expect("the state is stored");

    let encoded = service.work().encoded_parts;
    let mut names: Vec<&str> = files
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| encoded.contains(&Part::File(FileId::new(name.as_bytes()))))
        .collect();
    for (part, label) in
        [(Part::Shared, "the shared part"), (Part::State, "the state"), (Part::References, "the reference graphs")]
    {
        if encoded.contains(&part) {
            names.push(label);
        }
    }
    assert_eq!((names, encoded.len()), (vec!["app/Unrelated.sharp", "the state"], 2));
}

/// Spec sections 27 and 32: a file reads the modules of its namespaces only through their `imports` lines and
/// bindings, so a newline appended to `app/Module.sharp` compiles the module again and leaves every other compiled
/// file unread and unwritten.
#[test]
fn a_newline_in_a_module_rewrites_only_that_module_s_compiled_file() {
    let module = "    singleton Money = Money;\n";
    let (_, after, read) = compiled_after_edit(&shop_with_module(module), &shop_with_module(&format!("{module}\n")));

    assert!(matches!(after.get("app/Module.sharp"), Some(Compilation::Accepted(_))), "{after:?}");
    let sharp: Vec<&String> =
        after.keys().filter(|name| Path::new(name).extension().is_some_and(|extension| extension == "sharp")).collect();
    assert!(sharp.len() > 5, "{sharp:?}");
    for name in sharp.into_iter().filter(|name| *name != "app/Module.sharp") {
        assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
        assert!(!read.contains(name), "{name}: {read:?}");
    }
}

/// Spec section 27: a blank line above `app/Module.sharp` moves the module and changes nothing it says, an expression it
/// binds included, so the compile compiles the module again and keeps every other compiled file.
#[test]
fn a_blank_line_above_a_module_rewrites_only_that_module_s_compiled_file() {
    let base = shop_with_module("    singleton Money = new Money();\n");
    let mut moved = base.clone();
    let module = moved.iter_mut().find(|(name, _)| *name == "app/Module.sharp").expect("the module");
    module.1.insert(0, '\n');
    let (_, after, read) = compiled_after_edit(&base, &moved);

    assert!(matches!(after.get("app/Module.sharp"), Some(Compilation::Accepted(_))), "{after:?}");
    let sharp: Vec<&String> =
        after.keys().filter(|name| Path::new(name).extension().is_some_and(|extension| extension == "sharp")).collect();
    assert!(sharp.len() > 5, "{sharp:?}");
    for name in sharp.into_iter().filter(|name| *name != "app/Module.sharp") {
        assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
        assert!(!read.contains(name), "{name}: {read:?}");
    }
}

/// Spec section 32: a module's `imports` line limits what each file of its namespace imports, so one added to
/// `app/Module.sharp` gives each compiled file below it the module's new declarations, in the stamp of the module the
/// generation lists, and writes none of them again.
#[test]
fn an_import_added_to_a_module_gives_each_file_below_it_the_module_s_new_declarations() {
    let module = "    singleton Money = Money;\n";
    let base = shop_project(&shop_with_module(module));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let edited = shop_project(&shop_with_module(&format!("    imports Acme, Lib;\n{module}")));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, files, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);

    let declarations = header(accepted(&after, "app/Module.sharp")).unwrap().declarations_hash;
    assert_ne!(declarations, header(accepted(&before, "app/Module.sharp")).unwrap().declarations_hash);
    let rows = files.inputs();
    for name in ["app/Money.sharp", "app/Order.sharp", "app/Cash.sharp", "app/Rates.sharp", "app/Unrelated.sharp"] {
        assert!(matches!(after.get(name), Some(Compilation::Kept)), "{name}: {after:?}");
        let module =
            stamps_in(&rows, accepted(&before, name)).into_iter().find(|input| input.path == b"app/Module.sharp");
        assert_eq!(module.map(|input| input.declarations_hash), Some(declarations), "{name}");
    }
}

/// Spec section 32: a binding's new lifetime analyzes again only the files that ask for its service, and the compile
/// after it writes what a clean compile writes.
#[test]
fn a_binding_s_new_lifetime_compiles_what_a_clean_compile_writes() {
    let base = shop_project(&shop_with_module("    singleton Money = Money;\n"));
    let edited = shop_project(&shop_with_module("    transient Money = Money;\n"));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, files, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);
    let clean = compile(&mut analyzed(&edited), database_stamp(&edited));

    let rows = files.inputs();
    let resolved: BTreeMap<String, Compilation> = after
        .into_iter()
        .map(|(name, compilation)| match compilation {
            Compilation::Kept => {
                let code = accepted(&before, &name);
                (name, Compilation::Accepted(Made { code: code.to_vec(), inputs: stamps_in(&rows, code) }))
            }
            compilation => (name, compilation),
        })
        .collect();
    assert_eq!(whole(&engine_view(&resolved)), whole(&engine_view(&clean)));
}

/// Each compiled file of `compiled` as the engine decides whether to run it: an input that names the hash of an
/// import's declarations counts by that hash, whatever stamp it holds, so a file the compile keeps unread after a
/// body edit to such an import compares equal to the file a clean compile writes.
fn engine_view(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<String, Compilation> {
    compiled
        .iter()
        .map(|(name, compilation)| match compilation {
            Compilation::Accepted(made) => {
                let inputs: Vec<Input> = inputs(&made.inputs)
                    .into_iter()
                    .map(|input| {
                        if input.declarations_hash == [0; 16] {
                            input
                        } else {
                            Input { size: 0, mtime_ns: 0, hash: [0; 16], ..input }
                        }
                    })
                    .collect();
                (name.clone(), Compilation::Accepted(Made { code: made.code.clone(), inputs }))
            }
            Compilation::Refused(issues) => (name.clone(), Compilation::Refused(issues.clone())),
            Compilation::Kept => (name.clone(), Compilation::Kept),
        })
        .collect()
}

/// A xorshift generator, so a generated project is the same on every run.
struct Random(u64);

impl Random {
    /// A number below `bound`.
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        usize::try_from(self.0 % bound.max(1) as u64).expect("a number below a usize fits in one")
    }

    /// One time in three, one of the indexes below `below` that `wanted` accepts, and otherwise none. Most
    /// declarations then have no parent, interface or trait, so they form a forest of shallow trees, as in real
    /// code, and not one tree whose root reaches every declaration.
    fn earlier(&mut self, below: usize, wanted: impl Fn(usize) -> bool) -> Option<usize> {
        let candidates: Vec<usize> = (0..below).filter(|index| wanted(*index)).collect();

        (!candidates.is_empty() && self.below(3) == 0).then(|| candidates[self.below(candidates.len())])
    }
}

/// What the generated file at an index declares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Generated {
    Interface,
    Trait,
    Script,
    Class,
}

impl Generated {
    fn at(index: usize) -> Self {
        match index % 10 {
            0 => Self::Interface,
            1 => Self::Trait,
            2 => Self::Script,
            _ => Self::Class,
        }
    }
}

/// A deterministic project of `count` PHP files whose classes, interfaces, traits, functions and top-level code
/// reference each other at random through parents, signatures, bodies and constants. Every tenth file sits under
/// `vendor/`.
fn generated_project(count: usize, seed: u64) -> Vec<(String, String)> {
    let mut random = Random(seed);
    let class = |random: &mut Random| {
        let start = random.below(count);
        let index = (start..count).chain(0..start).find(|index| Generated::at(*index) == Generated::Class);
        format!("Class{}", index.expect("a generated project holds a class"))
    };
    // Most declared types are scalars, so a signature edit reaches part of the project, as it does in real code,
    // and not nearly all of it.
    let type_hint = |random: &mut Random| {
        if random.below(4) != 0 {
            return "int".to_string();
        }

        let index = random.below(count);
        match Generated::at(index) {
            Generated::Interface => format!("Interface{index}"),
            Generated::Class => format!("Class{index}"),
            Generated::Trait | Generated::Script => "int".to_string(),
        }
    };
    let signature = |random: &mut Random, name: &str| {
        format!("function {name}(?{} $x = null): ?{}", type_hint(random), type_hint(random))
    };
    let body = |random: &mut Random| {
        format!(
            "    {{\n        $value = {}::VALUE;\n        (new {}())->m0();\n\n        return null;\n    }}\n",
            class(random),
            class(random)
        )
    };

    (0..count)
        .map(|index| {
            let contents = match Generated::at(index) {
                Generated::Interface => {
                    let parent = random
                        .earlier(index, |earlier| Generated::at(earlier) == Generated::Interface)
                        .map(|parent| format!(" extends Interface{parent}"))
                        .unwrap_or_default();
                    format!("interface Interface{index}{parent}\n{{\n    public {};\n}}\n", signature(&mut random, "m0"))
                }
                Generated::Trait => format!(
                    "trait Trait{index}\n{{\n    public const TRAIT_VALUE = {index};\n\n    public {}\n{}}}\n",
                    signature(&mut random, &format!("t{index}")),
                    body(&mut random)
                ),
                Generated::Script => format!(
                    "{}\n{}\n$script = new {}();\n$script->m0();\necho {}::VALUE;\n",
                    signature(&mut random, &format!("f{index}")),
                    body(&mut random),
                    class(&mut random),
                    class(&mut random)
                ),
                Generated::Class => {
                    let parent = random
                        .earlier(index, |earlier| Generated::at(earlier) == Generated::Class)
                        .map(|parent| format!(" extends Class{parent}"))
                        .unwrap_or_default();
                    let interface = random
                        .earlier(index, |earlier| Generated::at(earlier) == Generated::Interface)
                        .map(|interface| format!(" implements Interface{interface}"))
                        .unwrap_or_default();
                    let trait_use = random
                        .earlier(index, |earlier| Generated::at(earlier) == Generated::Trait)
                        .map(|trait_use| format!("    use Trait{trait_use};\n\n"))
                        .unwrap_or_default();
                    let property = format!("    public ?{} $property = null;\n", type_hint(&mut random));
                    let methods: Vec<String> = (0..=random.below(3))
                        .map(|method| {
                            format!("\n    public {}\n{}", signature(&mut random, &format!("m{method}")), body(&mut random))
                        })
                        .collect();
                    format!(
                        "class Class{index}{parent}{interface}\n{{\n{trait_use}    public const VALUE = {index};\n\n{property}{}}}\n",
                        methods.concat()
                    )
                }
            };
            let folder = if index % 10 == 9 { "vendor/acme/generated/src" } else { "src" };

            (format!("{folder}/File{index}.php"), format!("<?php\n\nnamespace G;\n\n{contents}"))
        })
        .collect()
}

/// A law whose `add` calls `Rounding.sum`, which calls `Digits.keep` in a third file, beside a file no law reaches.
fn lawful_project() -> Database<'static> {
    lawful_project_with(&[("app/Order.sharp", ORDER)])
}

/// The law of [`lawful_project`] and its two files, beside `others`.
fn lawful_project_with(others: &[(&str, &str)]) -> Database<'static> {
    let lawful = [
        (
            "app/Shared/Money.sharp",
            "namespace App.Shared;\n\npublic class Money\n{\n    public Money(public int amount { get; }, public string currency { get; }) { }\n    public Money add(Money other) => new Money(Rounding.sum(this.amount, other.amount), this.currency);\n\n    law addKeepsCurrency(Money a, Money b) => a.add(b).currency == a.currency;\n}\n",
        ),
        (
            "app/Shared/Rounding.sharp",
            "namespace App.Shared;\n\npublic class Rounding\n{\n    public static int sum(int a, int b) => Digits.keep(a + b);\n}\n",
        ),
        (
            "app/Shared/Digits.sharp",
            "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n}\n",
        ),
    ];
    let files: Vec<(&str, &str)> = lawful.into_iter().chain(others.iter().copied()).collect();

    project(&files)
}

/// A run that restores the stored analysis after an edit to a file no law reaches checks no law file, and reports the
/// refusals of the law checks the stored run made, as a law's check holds until its file or a file it reaches changes.
#[test]
fn a_restored_analysis_keeps_the_law_checks_an_edit_leaves_alone() {
    let shape = (
        "app/Shared/Shape.sharp",
        "namespace App.Shared;\n\npublic class Shape : Figure\n{\n    public static bool isShape(Figure figure) => figure is Shape;\n\n    law shapeIsShape(Shape s) => Shape.isShape(s);\n}\n",
    );
    let figure = ("app/Shared/Figure.sharp", "namespace App.Shared;\n\npublic interface Figure\n{\n}\n");
    let base = lawful_project_with(&[("app/Order.sharp", ORDER), shape, figure]);
    let mut first = analyzed(&base);
    let refused = messages(
        &first
            .law_refusals(|_| true, |translations, _, errored| Ok(refusals(&translations, errored)))
            .expect("the laws are checked")
            .into_values()
            .flatten()
            .collect(),
    );
    assert_eq!(refused.len(), 1, "{refused:?}");
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let edited_order = format!("{ORDER}\n");
    let edited = lawful_project_with(&[("app/Order.sharp", &edited_order), shape, figure]);

    let mut later = restored(&first, &objects, &edited);
    later.analyze_incremental(None).expect("the recheck runs");
    let refusals = later
        .law_refusals(|_| true, |translations, _, errored| Ok(refusals(&translations, errored)))
        .expect("the laws are checked");

    assert_eq!(messages(&refusals.into_values().flatten().collect()), refused);
    assert_eq!(later.work().checked_law_files, HashSet::default());
}

/// Once the laws are translated, a compile keeps what the analysis gave the lowering only of each file a law reaches,
/// which [`IncrementalAnalysisService::law_refusals`] reads after it, so that analyzes none again.
#[test]
fn a_compile_keeps_the_lowering_inputs_of_the_files_a_law_reaches_alone() {
    let database = lawful_project();
    let mut service = analyzed_for_lowering(&database);

    compile(&mut service, empty_stamp);
    assert_eq!(analyzed_to_lower(&service), BTreeSet::new());
    service
        .law_refusals(|_| true, |translations, _, errored| Ok(refusals(&translations, errored)))
        .expect("the laws are translated");

    assert_eq!(analyzed_to_lower(&service), BTreeSet::new());
}

/// Spec section 28: a law is proven from its `.sharp` file alone, so its file's inputs are the sources its laws
/// reach, and no Lean file beside it.
#[test]
fn a_law_file_lists_every_source_its_law_reaches_as_inputs() {
    let database = lawful_project();
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    let money = input_paths(accepted_inputs(&compiled, "app/Shared/Money.sharp"));
    for input in ["app/Shared/Rounding.sharp", "app/Shared/Digits.sharp"] {
        assert!(money.iter().any(|path| path == input), "{input} is missing from {money:?}");
    }
    assert!(!money.iter().any(|path| path == "app/Shared/Money.lean"), "{money:?}");
}

/// A law of `Shelf` reaches `Bag`, whose header names `Iterable<string>`, which names no class, so the translation
/// of `Bag` reads the classes of its header as the checker does and both files compile.
#[test]
fn a_class_a_law_reaches_compiles_with_iterable_in_its_header() {
    let database = project(&[
        (
            "app/Bag.sharp",
            "namespace App;\n\npublic class Bag : Iterable<string>, Countable\n{\n    public Iterable<string> elements() => [\"tea\"];\n\n    public int count() => 1;\n}\n",
        ),
        (
            "app/Shelf.sharp",
            "namespace App;\n\npublic class Shelf\n{\n    law holdsOne(Bag bag) => bag.count() == 1;\n}\n",
        ),
    ]);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    accepted(&compiled, "app/Bag.sharp");
    accepted(&compiled, "app/Shelf.sharp");
}

/// `Row`'s base class is missing, so the analysis finds no `key` on it, and the call of it in `Reader` is the error
/// that refuses `Reader`, never a lowering that panics.
#[test]
fn a_call_of_a_member_of_a_class_whose_base_class_is_missing_refuses_its_file() {
    let database = project(&[
        ("app/Row.sharp", "namespace App;\n\npublic class Row : Missing\n{\n}\n"),
        (
            "app/Reader.sharp",
            "namespace App;\n\npublic class Reader\n{\n    public int? key(Row row) => row.key();\n}\n",
        ),
    ]);
    let mut service = analyzed(&database);

    let compiled = compile(&mut service, empty_stamp);

    let Some(Compilation::Refused(errors)) = compiled.get("app/Reader.sharp") else {
        panic!("app/Reader.sharp is not refused: {compiled:?}");
    };
    let codes: Vec<Option<&str>> = errors.iter().map(|issue| issue.code.as_deref()).collect();
    assert_eq!(codes, [Some("non-existent-method")], "{errors:?}");
}

/// A law reaches only what the members it reaches run. An attribute's constructor never runs as part of them, so
/// the law of `Level`, whose class and whose `meets` carry `[Tag]`, reaches neither `Tag` nor the `Bag` it holds,
/// while `Shelf` and its `count` carry `[Tag]` too, and `count` builds a `Tag`, so the law of `Shelf` reaches both
/// files. The check of the laws reads the reach a compile walks.
#[test]
fn a_law_reaches_no_attribute_of_what_it_reaches_and_every_class_its_code_builds() {
    let database = project(&[
        (
            "app/Level.sharp",
            "namespace App;\n\n[Tag]\npublic enum Level\n{\n    case View;\n    case Edit;\n\n    [Tag]\n    public bool meets(Level other) => this == other;\n\n    law meetsItself(Level a) => a.meets(a);\n}\n",
        ),
        (
            "app/Shelf.sharp",
            "namespace App;\n\n[Tag]\npublic class Shelf\n{\n    [Tag]\n    public int count()\n    {\n        const made = new Tag();\n        return 1;\n    }\n\n    law countsOne(Shelf shelf) => shelf.count() == 1;\n}\n",
        ),
        (
            "app/Tag.sharp",
            "namespace App;\n\n[Attribute(Attribute.TARGET_CLASS | Attribute.TARGET_METHOD)]\npublic class Tag\n{\n    public Bag bag { get; } = new Bag();\n}\n",
        ),
        ("app/Bag.sharp", "namespace App;\n\npublic class Bag\n{\n    public int size() => 1;\n}\n"),
    ]);
    let reached = std::cell::RefCell::new(Vec::new());
    let mut warm = analyzed(&database);

    compile_keeping_checked(
        &mut warm,
        CompiledFiles::default(),
        &BTreeMap::new(),
        empty_stamp,
        |_| false,
        |_, reach, _| {
            let reads = |law: &str, file: &str| {
                reach.files(FileId::new(law.as_bytes())).contains(&FileId::new(file.as_bytes()))
            };
            *reached.borrow_mut() = vec![
                reads("app/Level.sharp", "app/Level.sharp"),
                reads("app/Level.sharp", "app/Tag.sharp"),
                reads("app/Level.sharp", "app/Bag.sharp"),
                reads("app/Shelf.sharp", "app/Tag.sharp"),
                reads("app/Shelf.sharp", "app/Bag.sharp"),
            ];
            Ok(HashMap::default())
        },
    );

    assert_eq!(*reached.borrow(), [true, false, false, true, true]);
}

/// Spec section 32: a file whose check resolves services through modules names the module files of every namespace
/// it resolves through as inputs, with no file at most of them, so the engine refuses it after one is edited,
/// added or deleted. `app/Shop/Module.sharp` binds `Panel` of `App.Shop.Admin`, whose `Mailer` comes from
/// `app/Shop/Admin/Module.sharp`.
#[test]
fn a_module_test_module_or_listener_file_names_the_module_files_it_resolves_services_through() {
    let database = project(&[
        ("app/Mail/Mailer.sharp", "namespace App.Mail;\n\npublic effect abstract class Mailer\n{\n}\n"),
        ("app/Mail/SmtpMailer.sharp", "namespace App.Mail;\n\npublic class SmtpMailer : Mailer\n{\n}\n"),
        (
            "app/Shop/Admin/Panel.sharp",
            "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\n\npublic class Panel\n{\n    public Panel(private Mailer mailer) { }\n}\n",
        ),
        (
            "app/Shop/Admin/Module.sharp",
            "namespace App.Shop.Admin;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule\n{\n    singleton Mailer = SmtpMailer;\n}\n",
        ),
        (
            "app/Shop/Module.sharp",
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport App.Shop.Admin.Panel;\n\nmodule\n{\n    scoped Mailer = SmtpMailer;\n    singleton Panel = Panel;\n}\n",
        ),
        (
            "app/Shop/Module.Production.sharp",
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\n\nmodule : App.Shop\n{\n    singleton Mailer = SmtpMailer;\n}\n",
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Testing/Test.sharp",
            include_str!("../../../../composer/library/Sharp/Testing/Test.sharp"),
        ),
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Testing/Expect.sharp",
            include_str!("../../../../composer/library/Sharp/Testing/Expect.sharp"),
        ),
        (
            "tests/Shop/PanelTest.sharp",
            "namespace Tests.Shop;\n\nimport App.Mail.Mailer;\nimport App.Mail.SmtpMailer;\nimport Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\nmodule : App.Shop\n{\n    transient Mailer = SmtpMailer;\n}\n\npublic class PanelTest\n{\n    [Test]\n    public void checks() { Expect.that(this.one() == 1); }\n\n    private int one() => 1;\n}\n",
        ),
        ("app/Shop/OrderPaid.sharp", "namespace App.Shop;\n\npublic event OrderPaid(int orderId);\n"),
        (
            "app/Shop/Tick.sharp",
            "namespace App.Shop;\n\nimport App.Mail.Mailer;\n\npublic class Tick\n{\n    public Tick(private Mailer mailer) { }\n\n    public void count() on OrderPaid { }\n}\n",
        ),
    ]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));
    // Each module file the inputs of `name` name, and whether a file is at it, as its stamp says.
    let modules = |name: &str| -> Vec<(String, bool)> {
        inputs(accepted_inputs(&compiled, name))
            .into_iter()
            .filter(|input| input.path.ends_with(b".sharp"))
            .filter(|input| input.path.starts_with(b"Module.") || input.path.windows(8).any(|w| w == b"/Module."))
            .map(|input| (String::from_utf8_lossy(&input.path).into_owned(), input.hash != [0; 16]))
            .collect()
    };
    let names_each = |name: &str, paths: &[&str]| {
        let named = modules(name);
        for path in paths {
            let present = database.read_only().get(&FileId::new(path.as_bytes())).is_ok();
            assert!(named.contains(&((*path).to_owned(), present)), "{name} misses {path}: {named:?}");
        }
    };

    // A module names its folder's modules and those of each class its bindings build: `app/Mail/` for
    // `SmtpMailer` and `app/Shop/Admin/` for `Panel`.
    let base = ["app/Mail/Module.sharp", "app/Module.sharp", "app/Shop/Admin/Module.sharp"];
    names_each("app/Shop/Module.sharp", &[&base[..], &["app/Shop/Module.sharp"]].concat());
    assert!(
        !modules("app/Shop/Module.sharp").iter().any(|(path, _)| path == "app/Module.Production.sharp"),
        "a base module reads no environment's modules"
    );
    // An environment module also names its environment's module of each of those folders.
    names_each(
        "app/Shop/Module.Production.sharp",
        &[
            &base[..],
            &[
                "app/Shop/Module.sharp",
                "app/Mail/Module.Production.sharp",
                "app/Module.Production.sharp",
                "app/Shop/Admin/Module.Production.sharp",
                "app/Shop/Module.Production.sharp",
            ],
        ]
        .concat(),
    );
    // A test module names its own folders' modules and those of the namespace it overrides.
    names_each(
        "tests/Shop/PanelTest.sharp",
        &[&base[..], &["app/Shop/Module.sharp", "tests/Module.sharp", "tests/Shop/Module.sharp"]].concat(),
    );
    // A listener names the modules its constructor's services come from.
    names_each("app/Shop/Tick.sharp", &["app/Module.sharp", "app/Shop/Module.sharp"]);
    // A bound class's own check reads only the modules of its own folders, whose `imports` lines limit its imports.
    assert_eq!(
        modules("app/Shop/Admin/Panel.sharp"),
        [
            ("app/Module.sharp".to_owned(), false),
            ("app/Shop/Admin/Module.sharp".to_owned(), true),
            ("app/Shop/Module.sharp".to_owned(), true),
        ]
    );
}

/// A project whose program `tests/lib/Link.sharp` declares `App.Testing.Lib` in a test folder, and takes the
/// `Runtime` `app/Module.sharp` binds, with `module` as that module's bindings.
fn testing_link(module: &str) -> Vec<(&'static str, String)> {
    vec![
        ("app/Shared/Runtime.sharp", "namespace App.Shared;\n\npublic interface Runtime\n{\n}\n".to_owned()),
        ("app/Shared/LiveRuntime.sharp", "namespace App.Shared;\n\npublic class LiveRuntime : Runtime\n{\n}\n".to_owned()),
        ("app/Shared/QuietRuntime.sharp", "namespace App.Shared;\n\npublic class QuietRuntime : Runtime\n{\n}\n".to_owned()),
        (
            "app/Module.sharp",
            format!("namespace App;\n\nimport App.Shared.Runtime;\nimport App.Shared.LiveRuntime;\nimport App.Shared.QuietRuntime;\n\nmodule\n{{\n    {module}\n}}\n"),
        ),
        (
            "tests/lib/Link.sharp",
            "namespace App.Testing.Lib;\n\nimport App.Shared.Runtime;\n\npublic class Link\n{\n    public Link(private Runtime runtime) { }\n\n    public void main()\n    {\n    }\n}\n".to_owned(),
        ),
    ]
}

/// Spec section 32: a program's services come from the modules of its namespace and of each namespace above it,
/// wherever its file is, so an edit to `App`'s module gives the program of `App.Testing.Lib` under `tests/lib` the
/// module's new declarations in the generation's stamp of the module, with no new compiled file for it, and a file added
/// beside the module changes nothing else.
#[test]
fn an_edit_to_a_module_gives_each_program_of_its_namespace_its_new_declarations_wherever_its_file_is() {
    let base = shop_project(&testing_link("singleton Runtime = LiveRuntime;"));
    let mut warm = analyzed(&base);
    let (before, last, _) =
        compile_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new(), database_stamp(&base), |_| false);
    let link = input_paths(accepted_inputs(&before, "tests/lib/Link.sharp"));
    assert!(link.contains(&"app/Module.sharp".to_owned()), "{link:?}");
    let module = |inputs: &[Input]| {
        inputs.iter().find(|input| input.path == b"app/Module.sharp").map(|input| input.declarations_hash)
    };
    let declared = module(accepted_inputs(&before, "tests/lib/Link.sharp"));

    let edited = shop_project(&testing_link("singleton Runtime = QuietRuntime;"));
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let (after, last, _) = compile_keeping(&mut warm, last, &before, database_stamp(&edited), |_| true);
    assert!(matches!(after.get("tests/lib/Link.sharp"), Some(Compilation::Kept)), "{after:?}");
    let rows = last.inputs();
    let redeclared = stamps_in(&rows, accepted(&before, "tests/lib/Link.sharp"));
    assert_ne!(module(&redeclared), declared, "the module's declarations changed");

    let mut files = testing_link("singleton Runtime = QuietRuntime;");
    files.push(("app/Foo.sharp", "namespace App;\n\npublic class Foo\n{\n}\n".to_owned()));
    let added = shop_project(&files);
    warm.update_database(added.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    let previous: BTreeMap<String, Compilation> = after
        .into_iter()
        .map(|(name, compilation)| match compilation {
            Compilation::Kept => {
                let made =
                    Made { code: accepted(&before, &name).to_vec(), inputs: accepted_inputs(&before, &name).to_vec() };
                (name, Compilation::Accepted(made))
            }
            compilation => (name, compilation),
        })
        .collect();
    let (grown, _, _) = compile_keeping(&mut warm, last, &previous, database_stamp(&added), |_| true);
    let lowered: Vec<&String> = grown
        .iter()
        .filter(|(name, compilation)| *name != "app/Foo.sharp" && !matches!(compilation, Compilation::Kept))
        .map(|(name, _)| name)
        .collect();
    assert!(lowered.is_empty(), "adding app/Foo.sharp made stale {lowered:?}");
}

/// Spec section 32: a module added for a namespace sits in a folder that holds a file of the namespace, or in a
/// PSR-4 parent of one, so a program names the `Module.sharp` of each such folder of its namespace and of each
/// namespace above it, stamped absent while no file is there. `app/` holds no file of `App`, and is `App`'s
/// folder as the parent of `app/Shared/`, which holds `App.Shared`.
#[test]
fn a_program_names_the_module_file_each_folder_of_its_namespaces_would_hold() {
    let database = project(&[
        ("app/Shared/Runtime.sharp", "namespace App.Shared;\n\npublic interface Runtime\n{\n}\n"),
        (
            "tests/lib/Link.sharp",
            "namespace App.Testing.Lib;\n\npublic class Link\n{\n    public void main()\n    {\n    }\n}\n",
        ),
    ]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));

    let modules: Vec<(String, bool)> = inputs(accepted_inputs(&compiled, "tests/lib/Link.sharp"))
        .into_iter()
        .filter(|input| input.path.ends_with(b"Module.sharp"))
        .map(|input| (String::from_utf8_lossy(&input.path).into_owned(), input.hash != [0; 16]))
        .collect();
    assert_eq!(modules, [("app/Module.sharp".to_owned(), false), ("tests/lib/Module.sharp".to_owned(), false)]);
}

#[test]
fn a_file_the_lean_step_refuses_gets_its_issues_and_no_compiled_file() {
    let database = lawful_project();
    let mut service = analyzed(&database);
    let money = FileId::new(b"app/Shared/Money.sharp");

    let compiled = fresh(
        &mut service,
        empty_stamp,
        |_, _, _| {
            let mut issues = IssueCollection::default();
            issues.push(Issue::error("Law addKeepsCurrency is not proven."));
            Ok(HashMap::from_iter([(money, issues)]))
        },
        &Library::default(),
        |issues| issues,
    )
    .expect("the compile runs");

    for (file_id, compilation) in &compiled {
        match compilation {
            Compilation::Refused(issues) if *file_id == money => {
                assert_eq!(messages(issues), ["Law addKeepsCurrency is not proven."]);
            }
            Compilation::Accepted(_) if *file_id != money => {}
            other => panic!("{file_id:?}: {other:?}"),
        }
    }
}

/// The law check gets each file the analysis reported an error in, as `law_refusals` does, whether or not its
/// errors refuse it: a law that reaches it is refused for its errors, and one that reaches a file with none that
/// was left untranslated, as one whose lowering panicked, is the checker's bug.
#[test]
fn the_law_check_gets_each_file_the_analysis_reported_an_error_in() {
    let database = project(&[
        (
            "app/Shared/Money.sharp",
            "namespace App.Shared;\n\npublic class Money\n{\n    public static int kept(int a) => Digits.keep(a);\n\n    law keeps(int a) => Money.kept(a) == a;\n}\n",
        ),
        (
            "app/Shared/Digits.sharp",
            "namespace App.Shared;\n\npublic class Digits\n{\n    public static int keep(int a) => a;\n\n    public static int broken() => \"text\";\n}\n",
        ),
    ]);
    let digits = FileId::new(b"app/Shared/Digits.sharp");
    let refusing_none = |_: IssueCollection| IssueCollection::default();
    for refusing in [(|issues| issues) as fn(IssueCollection) -> IssueCollection, refusing_none] {
        let mut service = analyzed(&database);
        let mut checked = None;

        fresh(
            &mut service,
            empty_stamp,
            |_, _, errored| {
                checked = Some(errored.clone());
                Ok(HashMap::default())
            },
            &Library::default(),
            refusing,
        )
        .expect("the compile runs");

        assert_eq!(checked, Some(HashSet::from_iter([digits])));
    }
}

#[test]
fn a_failed_law_check_reports_itself_as_the_law_check() {
    let database = lawful_project();
    let mut service = analyzed(&database);

    let error = fresh(
        &mut service,
        empty_stamp,
        |_, _, _| Err(std::io::Error::other("the law checker failed with exit status: 1")),
        &Library::default(),
        |issues| issues,
    )
    .expect_err("the law check failed");

    assert_eq!(error.to_string(), "The laws could not be checked: the law checker failed with exit status: 1.");
}

/// A project whose `Report` reads what the headers of `Invoice`, `Taxable` and `Status` say they inherit, and whose
/// `Notice` reads the effects the `extern` declaration of `Mailer` gives it.
fn headers() -> Vec<(&'static str, String)> {
    vec![
        ("app/Shop/Document.sharp", "namespace App.Shop;\n\npublic class Document\n{\n    public int pages()\n    {\n        return 1;\n    }\n}\n".to_string()),
        ("app/Shop/Record.sharp", "namespace App.Shop;\n\npublic class Record\n{\n    public int rows()\n    {\n        return 2;\n    }\n}\n".to_string()),
        ("app/Shop/Payable.sharp", "namespace App.Shop;\n\npublic interface Payable\n{\n    int amount();\n}\n".to_string()),
        ("app/Shop/Taxable.sharp", "namespace App.Shop;\n\npublic interface Taxable : Payable\n{\n}\n".to_string()),
        ("app/Shop/Invoice.sharp", "namespace App.Shop;\n\npublic class Invoice : Document, Payable\n{\n    public int amount()\n    {\n        return 5;\n    }\n}\n".to_string()),
        ("app/Shop/Status.sharp", "namespace App.Shop;\n\npublic enum Status : Payable\n{\n    case Open;\n\n    public int amount() => 1;\n}\n".to_string()),
        ("app/Shop/Report.sharp", "namespace App.Shop;\n\npublic class Report\n{\n    public int pages(Invoice invoice)\n    {\n        return invoice.pages();\n    }\n\n    public int settle(Invoice invoice)\n    {\n        return this.pay(invoice);\n    }\n\n    public int tax(Taxable taxable)\n    {\n        return taxable.amount();\n    }\n\n    public int due()\n    {\n        return this.pay(Status.Open);\n    }\n\n    private int pay(Payable payable)\n    {\n        return payable.amount();\n    }\n}\n".to_string()),
        ("app/Lib/Mailer.php", "<?php\n\nnamespace Mail;\n\nfinal class Mailer\n{\n    public static function subject(string $text): string\n    {\n        return $text;\n    }\n}\n".to_string()),
        ("app/Stubs/Mail.sharp", "namespace App.Stubs;\n\nimport Mail.Mailer;\n\nextern Mailer uses none;\n".to_string()),
        ("app/Shop/Notice.sharp", "namespace App.Shop;\n\nimport Mail.Mailer;\n\npublic class Notice\n{\n    public Notice(private string name) { }\n\n    public string text => Mailer.subject(this.name);\n\n    law titled(Notice notice) => notice.text != \"\";\n}\n".to_string()),
        ("app/Shop/Rates.sharp", "namespace App.Shop;\n\npublic interface Rates\n{\n    int rate(int id);\n}\n".to_string()),
        ("app/Shop/Quote.sharp", "namespace App.Shop;\n\npublic class Quote\n{\n    public Quote(private Rates rates) { }\n\n    public int price => this.rates.rate(1);\n\n    law priced(Quote quote) => quote.price > 0;\n}\n".to_string()),
        ("app/Shop/Payments.sharp", "namespace App.Shop;\n\npublic class Payments\n{\n    public int charge(int cents) => cents;\n}\n".to_string()),
        ("app/Shop/Checkout.sharp", "namespace App.Shop;\n\npublic class Checkout\n{\n    public Checkout(private Payments payments) { }\n\n    public int total => this.payments.charge(100);\n\n    law totaled(Checkout checkout) => checkout.total > 0;\n}\n".to_string()),
        ("app/Shop/Base.sharp", "namespace App.Shop;\n\npublic abstract class Base\n{\n    public int size() => 1;\n}\n".to_string()),
        ("app/Shop/Kept.sharp", "namespace App.Shop;\n\npublic class Kept : Base\n{\n}\n".to_string()),
        ("app/Shop/Shelf.sharp", "namespace App.Shop;\n\npublic class Shelf\n{\n    public Shelf(private Kept kept) { }\n\n    public int count => this.kept.size();\n\n    law counted(Shelf shelf) => shelf.count > 0;\n}\n".to_string()),
    ]
}

/// The key of each accepted file's compiled file, and the messages of each refused file.
fn outcomes(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<[u8; 16], Vec<String>>> {
    compiled
        .iter()
        .map(|(name, compilation)| {
            let outcome = match compilation {
                Compilation::Accepted(made) => Ok(compiled_key(&made.code)),
                Compilation::Refused(issues) => Err(messages(issues)),
                Compilation::Kept => panic!("{name} was kept unread"),
            };
            (name.as_str(), outcome)
        })
        .collect()
}

#[test]
fn a_compile_after_an_edit_to_a_header_or_an_extern_matches_a_clean_compile() {
    let base = shop_project(&headers());

    for (edited_file, from, to) in [
        ("app/Shop/Invoice.sharp", "Invoice : Document,", "Invoice : Record,"),
        ("app/Shop/Invoice.sharp", "Document, Payable", "Document"),
        ("app/Shop/Taxable.sharp", "Taxable : Payable", "Taxable"),
        ("app/Shop/Status.sharp", "Status : Payable", "Status"),
        ("app/Stubs/Mail.sharp", "extern Mailer uses none;", "extern Mailer uses Http;"),
        ("app/Shop/Rates.sharp", "int rate(int id);", "int rate(int id) uses Http;"),
        ("app/Shop/Payments.sharp", "public class Payments", "public effect abstract class Payments"),
        ("app/Shop/Base.sharp", "public abstract class Base", "public abstract effect class Base"),
    ] {
        let mut files = headers();
        let (_, contents) = files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
        assert!(contents.contains(from), "{edited_file} holds `{from}`");
        *contents = contents.replace(from, to);
        let edited = shop_project(&files);

        let mut warm = analyzed(&base);
        compile(&mut warm, empty_stamp);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm = compile(&mut warm, empty_stamp);
        let clean = compile(&mut analyzed(&edited), empty_stamp);

        assert!(
            outcomes(&clean).iter().any(|(name, outcome)| *name != edited_file && outcome.is_err()),
            "`{to}` refuses a file that reads {edited_file}: {:#?}",
            outcomes(&clean)
        );
        assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
    }
}

/// A project whose `Shelf` and `Orders` read the bounds of the type parameters of `Box`, `Source` and `Tools.same`,
/// and whose `Reader` reads the variance of `Feed`'s and the count of `Pair`'s.
fn bounds() -> Vec<(&'static str, String)> {
    vec![
        ("app/Shop/Entity.sharp", "namespace App.Shop;\n\npublic abstract class Entity\n{\n}\n".to_string()),
        ("app/Shop/Order.sharp", "namespace App.Shop;\n\npublic class Order : Entity\n{\n}\n".to_string()),
        ("app/Shop/Customer.sharp", "namespace App.Shop;\n\npublic class Customer\n{\n}\n".to_string()),
        ("app/Shop/Box.sharp", "namespace App.Shop;\n\npublic class Box<TItem : Entity>\n{\n    public Box() { }\n}\n".to_string()),
        ("app/Shop/Source.sharp", "namespace App.Shop;\n\npublic interface Source<TItem : Entity>\n{\n    TItem? first();\n}\n".to_string()),
        ("app/Shop/Tools.sharp", "namespace App.Shop;\n\npublic class Tools\n{\n    public static T same<T : Entity>(T value) => value;\n}\n".to_string()),
        ("app/Shop/Shelf.sharp", "namespace App.Shop;\n\npublic class Shelf\n{\n    public Box<Order> box() => new Box<Order>();\n\n    public Order same(Order order) => Tools.same(order);\n}\n".to_string()),
        ("app/Shop/Orders.sharp", "namespace App.Shop;\n\npublic class Orders : Source<Order>\n{\n    public Order? first() => null;\n}\n".to_string()),
        ("app/Shop/Feed.sharp", "namespace App.Shop;\n\npublic interface Feed<out TItem : Entity>\n{\n    TItem? next();\n}\n".to_string()),
        ("app/Shop/Pair.sharp", "namespace App.Shop;\n\npublic class Pair<TFirst>\n{\n    public Pair() { }\n}\n".to_string()),
        ("app/Shop/Reader.sharp", "namespace App.Shop;\n\npublic class Reader\n{\n    public Entity? read(Feed<Entity> feed) => feed.next();\n\n    public Entity? orders(Feed<Order> feed) => this.read(feed);\n\n    public Pair<Order> pair() => new Pair<Order>();\n}\n".to_string()),
    ]
}

#[test]
fn a_compile_after_an_edit_to_a_type_parameter_list_matches_a_clean_compile() {
    let base = shop_project(&bounds());

    for (edited_file, from, to) in [
        ("app/Shop/Box.sharp", "<TItem : Entity>", "<TItem : Customer>"),
        ("app/Shop/Source.sharp", "<TItem : Entity>", "<TItem : Customer>"),
        ("app/Shop/Tools.sharp", "<T : Entity>", "<T : Customer>"),
        ("app/Shop/Feed.sharp", "<out TItem : Entity>", "<TItem : Entity>"),
        ("app/Shop/Pair.sharp", "<TFirst>", "<TFirst, TSecond>"),
    ] {
        let mut files = bounds();
        let (_, contents) = files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
        assert!(contents.contains(from), "{edited_file} holds `{from}`");
        *contents = contents.replace(from, to);
        let edited = shop_project(&files);

        let mut warm = analyzed(&base);
        compile(&mut warm, empty_stamp);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm = compile(&mut warm, empty_stamp);
        let clean = compile(&mut analyzed(&edited), empty_stamp);

        assert!(
            outcomes(&clean).iter().any(|(name, outcome)| *name != edited_file && outcome.is_err()),
            "`{to}` refuses a file that reads {edited_file}: {:#?}",
            outcomes(&clean)
        );
        assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
    }
}

/// A project whose `Report` reads a library's constant through its namespace, `Pdf.DEFAULT_DPI`, and a constant the
/// library declares in PHP's root namespace beside its classes, `Pdf.APP_VERSION`, spec section 23, each declared in
/// a plain PHP file of the project.
fn constants() -> Vec<(&'static str, String)> {
    vec![
        (
            "lib/Pdf.php",
            "<?php\n\nnamespace Vendor\\Pdf;\n\nconst DEFAULT_DPI = 300;\n\nfinal class Document\n{\n}\n".to_string(),
        ),
        ("lib/version.php", "<?php\n\nconst APP_VERSION = 3;\n".to_string()),
        (
            "app/Shop/Externs.sharp",
            "namespace App.Shop;\n\nimport Vendor.Pdf;\n\nextern namespace Pdf for APP_VERSION;\n".to_string(),
        ),
        ("app/Shop/Report.sharp", "namespace App.Shop;\n\nimport Vendor.Pdf;\n\npublic class Report\n{\n    public int dpi() => Pdf.DEFAULT_DPI;\n\n    public int version() => Pdf.APP_VERSION;\n}\n".to_string()),
    ]
}

/// A read of a constant through its namespace lists the file that declares it as an input, as a call of a
/// function through its namespace does, so the engine refuses the compiled file once that file changes.
#[test]
fn a_read_of_a_constant_through_its_namespace_lists_the_file_that_declares_it_as_an_input() {
    let database = shop_project(&constants());

    let compiled = compile(&mut analyzed(&database), empty_stamp);

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/Shop/Report.sharp")),
        ["app/Module.sharp", "app/Shop/Module.sharp", "app/Shop/Report.sharp", "lib/Pdf.php", "lib/version.php"]
    );
}

/// Deleting a constant a file reads through its namespace, or changing its value's type, refuses that file, and a
/// compile after the edit refuses it as a clean compile does.
#[test]
fn a_compile_after_an_edit_to_a_constant_read_through_its_namespace_matches_a_clean_compile() {
    let base = shop_project(&constants());

    for (edited_file, from, to) in [
        ("lib/Pdf.php", "const DEFAULT_DPI = 300;\n", ""),
        ("lib/Pdf.php", "DEFAULT_DPI = 300;", "DEFAULT_DPI = \"300\";"),
        ("lib/version.php", "const APP_VERSION = 3;\n", ""),
        ("lib/version.php", "APP_VERSION = 3;", "APP_VERSION = \"3\";"),
    ] {
        let mut files = constants();
        let (_, contents) = files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
        assert!(contents.contains(from), "{edited_file} holds `{from}`");
        *contents = contents.replace(from, to);
        let edited = shop_project(&files);

        let mut warm = analyzed(&base);
        compile(&mut warm, empty_stamp);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm = compile(&mut warm, empty_stamp);
        let clean = compile(&mut analyzed(&edited), empty_stamp);

        assert!(outcomes(&clean)["app/Shop/Report.sharp"].is_err(), "`{to}` refuses Report: {:#?}", outcomes(&clean));
        assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
    }
}

/// A `uses` that names no effect is refused with the effects its file can name. A class elsewhere that becomes
/// an effect class, in the file's namespace or in another, gives the same message after the edit as a clean compile
/// does.
#[test]
fn a_uses_refusal_after_another_class_becomes_an_effect_class_matches_a_clean_compile() {
    let files = || {
        vec![
            (
                "app/Shop/Gateway.sharp",
                "namespace App.Shop;\n\npublic interface Gateway\n{\n    int charge(int cents) uses Payments;\n}\n"
                    .to_string(),
            ),
            ("app/Shop/Payments.sharp", "namespace App.Shop;\n\npublic class Payments\n{\n}\n".to_string()),
            ("app/Shop/Base.sharp", "namespace App.Shop;\n\npublic abstract class Base\n{\n}\n".to_string()),
            ("app/Vault/Vault.sharp", "namespace App.Vault;\n\npublic class Vault\n{\n}\n".to_string()),
        ]
    };
    let base = shop_project(&files());

    for (edited_file, from, to) in [
        ("app/Shop/Base.sharp", "public abstract class Base", "public abstract effect class Base"),
        ("app/Vault/Vault.sharp", "public class Vault", "public effect abstract class Vault"),
    ] {
        let mut edited_files = files();
        let (_, contents) =
            edited_files.iter_mut().find(|(name, _)| *name == edited_file).expect("the edited file exists");
        *contents = contents.replace(from, to);
        let edited = shop_project(&edited_files);

        let mut warm = analyzed(&base);
        compile(&mut warm, empty_stamp);
        warm.update_database(edited.read_only());
        warm.analyze_incremental(None).expect("the warm path runs");
        let warm = compile(&mut warm, empty_stamp);
        let clean = compile(&mut analyzed(&edited), empty_stamp);

        assert!(outcomes(&clean)["app/Shop/Gateway.sharp"].is_err(), "{:#?}", outcomes(&clean));
        assert_eq!(outcomes(&warm), outcomes(&clean), "{edited_file}: `{from}` to `{to}`");
    }
}

/// Each spec section 23 refusal of `service`, as `file: message`.
fn named_like_a_namespace(service: &IncrementalAnalysisService) -> Vec<String> {
    let mut refusals: Vec<String> = service
        .last_issues()
        .expect("the service holds an analysis")
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("name-already-in-use"))
        .map(|issue| {
            let file = service.database().get(&issue.primary_span().expect("a primary span").file_id);
            format!("{}: {}", String::from_utf8_lossy(&file.expect("the file exists").name), issue.message)
        })
        .collect();
    refusals.sort_unstable();
    refusals
}

/// Spec section 23 refuses `Store` while a PHP# class sits in the namespace `App.Tenant.Store`, so a file added to
/// or removed from `app/Tenant/Store/` changes whether the unchanged file of `Store` is refused, in a one-off compile
/// and under `mago analyze --watch`, which analyzes with `diff`. In the last row the namespace already holds a plain
/// PHP class, and only the PHP# file added to it refuses the plain PHP `Store`.
#[test]
fn a_compile_after_the_folder_named_like_a_class_gains_or_loses_a_class_matches_a_clean_compile() {
    let store = ("app/Tenant/Store.sharp", "namespace App.Tenant;\n\npublic class Store\n{\n}\n".to_string());
    let receipts =
        ("app/Tenant/Store/Receipts.sharp", "namespace App.Tenant.Store;\n\npublic class Receipts\n{\n}\n".to_string());
    let php_store = ("app/Tenant/Store.php", "<?php\n\nnamespace App\\Tenant;\n\nclass Store\n{\n}\n".to_string());
    let php_order =
        ("app/Tenant/Store/Order.php", "<?php\n\nnamespace App\\Tenant\\Store;\n\nclass Order\n{\n}\n".to_string());
    let alone = vec![store.clone()];
    let beside = vec![store, receipts.clone()];
    let php = vec![php_store.clone(), php_order.clone()];
    let receipts_alone = vec![php_order.clone(), receipts.clone()];
    let php_beside = vec![php_store, php_order, receipts];
    let refused =
        "app/Tenant/Store.sharp: `App.Tenant.Store` is both a class and a namespace: rename the class or the folder.";
    let php_refused =
        "app/Tenant/Store.php: `App\\Tenant\\Store` is both a class and a namespace: rename the class or the folder.";
    let sharp_refused = "app/Tenant/Store/Receipts.sharp: `App.Tenant.Store` is both a plain PHP class and a namespace: rename the class or the folder.";

    for diff in [false, true] {
        for (before, after, expected) in [
            (&alone, &beside, vec![refused]),
            (&beside, &alone, vec![]),
            (&php, &php_beside, vec![php_refused, sharp_refused]),
            (&receipts_alone, &php_beside, vec![php_refused, sharp_refused]),
            (&php_beside, &receipts_alone, vec![]),
        ] {
            let (base, edited) = (shop_project(before), shop_project(after));

            let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let mut clean = analyzed(&edited);
            let clean_compiled = compile(&mut clean, empty_stamp);

            let names = |files: &[(&str, String)]| files.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ");
            let row = format!("diff {diff}: {} to {}", names(before), names(after));
            assert_eq!(named_like_a_namespace(&clean), expected, "{row}");
            assert_eq!(named_like_a_namespace(&warm), expected, "{row}");
            assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
        }
    }
}

/// Spec section 20.1: a `match` over a sealed interface handles each class of its namespace that implements it, so a
/// file added to or removed from that namespace changes whether the unchanged file of the `match` is refused, in a
/// one-off compile and under `mago analyze --watch`, which analyzes with `diff`.
#[test]
fn a_compile_after_a_sealed_interface_gains_or_loses_an_implementer_matches_a_clean_compile() {
    let implementer = |name: &str| {
        (
            if name == "Popup" { "app/PopupInteraction.sharp" } else { "app/ScrollInteraction.sharp" },
            format!(
                "namespace App;\n\npublic class {name}Interaction : Interaction\n{{\n    public string name() => \"{name}\";\n}}\n"
            ),
        )
    };
    let interaction = (
        "app/Interaction.sharp",
        "namespace App;\n\npublic sealed interface Interaction\n{\n    string name();\n}\n".to_string(),
    );
    let shop = (
        "app/Shop.sharp",
        "namespace App;\n\npublic class Shop\n{\n    public string run(Interaction interaction) => match (interaction) {\n        PopupInteraction popup => popup.name(),\n    };\n}\n"
            .to_string(),
    );
    let popup_only = vec![interaction.clone(), shop.clone(), implementer("Popup")];
    let both = vec![interaction, shop, implementer("Popup"), implementer("Scroll")];

    for diff in [false, true] {
        for (before, after, refused) in [(&popup_only, &both, true), (&both, &popup_only, false)] {
            let (base, edited) = (shop_project(before), shop_project(after));

            let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm = compile(&mut warm, empty_stamp);
            let clean = compile(&mut analyzed(&edited), empty_stamp);

            let row = format!("diff {diff}: {} to {} files", before.len(), after.len());
            let shop_refusal = match &clean["app/Shop.sharp"] {
                Compilation::Refused(issues) => messages(issues),
                Compilation::Accepted(_) | Compilation::Kept => Vec::new(),
            };
            let expected: Vec<String> =
                if refused { vec!["This `match` misses `ScrollInteraction`.".to_string()] } else { Vec::new() };
            assert_eq!(shop_refusal, expected, "{row}");
            assert_eq!(outcomes(&warm), outcomes(&clean), "{row}");
        }
    }
}

/// Each spec section 26 refusal of `service`, as `file: message`.
fn hidden_members(service: &IncrementalAnalysisService) -> Vec<String> {
    let mut refusals: Vec<String> = service
        .last_issues()
        .expect("the service holds an analysis")
        .iter()
        .filter(|issue| issue.message.ends_with("so this extension member never runs."))
        .map(|issue| {
            let file = service.database().get(&issue.primary_span().expect("a primary span").file_id);
            format!("{}: {}", String::from_utf8_lossy(&file.expect("the file exists").name), issue.message)
        })
        .collect();
    refusals.sort_unstable();
    refusals
}

const WALLET: &str = "<?php\n\nnamespace Lib;\n\nclass Wallet\n{\n    public int $balance = 0;\n}\n";
const WALLET_EXTENSIONS: &str = "namespace App.Wallets;\n\nimport Lib.Wallet;\n\npublic static class WalletExtensions\n{\n    extension(Wallet wallet)\n    {\n        public int total() => wallet.balance + 1;\n    }\n}\n";
const WALLET_REPORT: &str = "namespace App;\n\nimport App.Wallets.WalletExtensions;\nimport Lib.Purse;\n\npublic class Report\n{\n    public int of(Purse purse)\n    {\n        return purse.wallet().total();\n    }\n}\n";

/// Spec section 26: an imported class's extensions apply to the whole file, so a file reads each class it imports
/// though it names none of its members, and compiles again when the class gains an extension member.
#[test]
fn a_file_reads_each_class_it_imports() {
    let reader = "namespace App;\n\nimport App.Wallets.WalletExtensions;\n\npublic class Reader\n{\n    public int one() => 1;\n}\n";
    let files = |extensions: &str| {
        vec![
            ("lib/Wallet.php", WALLET.to_string()),
            ("app/Wallets/WalletExtensions.sharp", extensions.to_string()),
            ("app/Reader.sharp", reader.to_string()),
        ]
    };
    let gained =
        WALLET_EXTENSIONS.replace("public int total()", "public int count() => 0;\n\n        public int total()");

    let before = compile(&mut analyzed(&shop_project(&files(WALLET_EXTENSIONS))), empty_stamp);
    let after = compile(&mut analyzed(&shop_project(&files(&gained))), empty_stamp);

    let reader = accepted(&before, "app/Reader.sharp");
    let reader_inputs = accepted_inputs(&before, "app/Reader.sharp");
    assert!(
        input_paths(reader_inputs).contains(&"app/Wallets/WalletExtensions.sharp".to_string()),
        "{:?}",
        input_paths(reader_inputs)
    );
    assert_ne!(compiled_key(reader), compiled_key(accepted(&after, "app/Reader.sharp")));
}

/// Spec section 26 refuses an extension member named like a real member its receiver's class declares or
/// inherits, so a member of that name joining or leaving that class, or a class above it, changes whether the
/// unchanged file of the extension is refused, and gives the unchanged file that calls the member a new key, though
/// it reaches the wallet through `Purse.wallet()` and never names `Wallet`. A class below the receiver's competes
/// with no extension, so its member changes neither. Each row edits only a PHP file. The refusals match a clean
/// analysis in a one-off compile and under `mago analyze --watch`, which analyzes with `diff` and never compiles,
/// and each compiled file matches a clean compile after its header.
#[test]
fn a_compile_after_a_class_an_extension_receiver_is_gains_or_loses_its_member_matches_a_clean_compile() {
    let wallets = |wallet: &str, family: &str| {
        vec![
            ("lib/Wallet.php", wallet.to_string()),
            ("lib/Family.php", format!("<?php\n\nnamespace Lib;\n\n{family}")),
            (
                "lib/Purse.php",
                "<?php\n\nnamespace Lib;\n\nclass Purse\n{\n    public function wallet(): Wallet\n    {\n        return new Wallet();\n    }\n}\n".to_string(),
            ),
            ("app/Wallets/WalletExtensions.sharp", WALLET_EXTENSIONS.to_string()),
            ("app/Report.sharp", WALLET_REPORT.to_string()),
            (
                "app/Stubs/Lib.sharp",
                "namespace App.Stubs;\n\nimport Lib.Base;\nimport Lib.Purse;\nimport Lib.Wallet;\n\nextern Base uses none;\nextern Purse uses none;\nextern Wallet uses none;\n".to_string(),
            ),
        ]
    };
    let total = "\n{\n    public function total(): int\n    {\n        return 9;\n    }\n}\n";
    let plain = "class Base\n{\n}\n\nclass Audited extends Wallet\n{\n}\n";
    let below = format!("class Base\n{{\n}}\n\nclass Audited extends Wallet{total}");
    let above = format!("class Base{total}\nclass Audited extends Wallet\n{{\n}}\n");
    let wallet = WALLET.replace("class Wallet", "class Wallet extends Base");
    let method = wallet.replace(
        "public int $balance = 0;",
        "public int $balance = 0;\n\n    public function total(): int\n    {\n        return 9;\n    }",
    );
    let docblock = wallet.replace("class Wallet", "/** @method int total() */\nclass Wallet");

    // Each row: the files without the member, the files with it, and the refusal the member brings, if any.
    let rows = [
        (wallets(&wallet, plain), wallets(&method, plain), Some("`Wallet`")),
        (wallets(&wallet, plain), wallets(&docblock, plain), Some("`Wallet`")),
        (wallets(&wallet, plain), wallets(&wallet, &above), Some("`Wallet`")),
        (wallets(&wallet, plain), wallets(&wallet, &below), None),
    ];

    for (without, with, member) in &rows {
        for (before, after) in [(without, with), (with, without)] {
            let (base, edited) = (shop_project(before), shop_project(after));
            let row = format!("{member:?} {}", if after == with { "added" } else { "removed" });
            let expected: Vec<String> = member
                .filter(|_| after == with)
                .map(|class| {
                    format!(
                        "app/Wallets/WalletExtensions.sharp: {class} already declares `total()`, so this extension member never runs."
                    )
                })
                .into_iter()
                .collect();

            for diff in [false, true] {
                let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
                warm.update_database(edited.read_only());
                warm.analyze_incremental(None).expect("the warm path runs");
                assert_eq!(hidden_members(&warm), expected, "diff {diff}: {row}");
            }

            let mut warm = analyzed(&base);
            let base_compiled = compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let mut clean = analyzed(&edited);
            let clean_compiled = compile(&mut clean, empty_stamp);

            assert_eq!(hidden_members(&clean), expected, "{row}");
            assert_eq!(
                compiled_key(accepted(&base_compiled, "app/Report.sharp"))
                    != compiled_key(accepted(&clean_compiled, "app/Report.sharp")),
                member.is_some(),
                "{row}: the caller compiles again only when the member competes"
            );
            assert_eq!(bodies(&warm_compiled), bodies(&clean_compiled), "{row}");
        }
    }
}

/// The bytes from the declarations hash of each accepted file's compiled file, then the stamps of its inputs, and the messages
/// of each refused file. A warm key can differ from a clean one while these match: incremental analysis keeps the
/// references a method it analyzes again made before, so a warm compile reads members a clean one does not, and
/// compiles its file again once more than it needs to.
fn bodies(compiled: &BTreeMap<String, Compilation>) -> BTreeMap<&str, Result<Vec<u8>, Vec<String>>> {
    compiled
        .iter()
        .map(|(name, compilation)| {
            let outcome = match compilation {
                Compilation::Accepted(made) => Ok([
                    &made.code[std::mem::offset_of!(sharp_unit_header, declarations_hash)..],
                    unit::generation_inputs(Vec::new(), made.inputs.clone(), [0; 16], &Library::default()).as_slice(),
                ]
                .concat()),
                Compilation::Refused(issues) => Err(messages(issues)),
                Compilation::Kept => panic!("{name} was kept unread"),
            };
            (name.as_str(), outcome)
        })
        .collect()
}

const SHAPE: &str =
    "namespace App;\n\npublic class Shape\n{\n    public int size(Random random) => Random.size();\n}\n";
const RANDOM: &str = "namespace App;\n\npublic class Random\n{\n    public static int size() => 1;\n}\n";

/// Spec section 23: a class of the file's namespace wins over the class `Sharp` imports by default, so the unchanged
/// `Shape`, whose bare `Random` meant the missing `Sharp.Random`, compiles once `app/App/Random.sharp` declares
/// `App.Random`, and is refused again once it is removed, in a one-off compile and under `mago analyze --watch`. An
/// edit to `Shape` itself keeps its bare `Random` naming `App.Random`.
#[test]
fn a_compile_after_the_namespace_gains_or_loses_a_class_named_like_a_default_class_matches_a_clean_compile() {
    let alone = vec![("app/App/Shape.sharp", SHAPE.to_string())];
    let beside = vec![("app/App/Shape.sharp", SHAPE.to_string()), ("app/App/Random.sharp", RANDOM.to_string())];
    let edited_shape = SHAPE.replace(
        "Random.size();\n",
        "Random.size();\n\n    public int twice(Random random) => this.size(random) * 2;\n",
    );
    let shape_edited = vec![("app/App/Shape.sharp", edited_shape), ("app/App/Random.sharp", RANDOM.to_string())];

    for diff in [false, true] {
        for (name, before, after, accepted) in [
            ("Random added", &alone, &beside, true),
            ("Random removed", &beside, &alone, false),
            ("Shape edited", &beside, &shape_edited, true),
        ] {
            let (base, edited) = (shop_project(before), shop_project(after));

            let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

            let row = format!("diff {diff}: {name}");
            assert_eq!(outcomes(&clean_compiled)["app/App/Shape.sharp"].is_ok(), accepted, "{row}");
            assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
        }
    }
}

/// Spec section 23: an analysis given another's scans compiles as a clean analysis of its own files. A host's stub
/// that declares the plain PHP `App\Random`, which only the second analysis holds, wins over the default
/// `Sharp.Random` that `Shape`'s bare `Random` names in the first, so the second refuses `Shape` for the stub's
/// class, which no `extern` line declares. A file edited between the two analyses compiles as edited: `Counter`'s
/// new `two` calls its new `three`, which the first analysis's scan of `Counter` doesn't declare.
#[test]
fn an_analysis_given_another_analysis_scans_compiles_as_a_clean_analysis_of_its_own_files() {
    const STUB: &str = "<?php\n\nnamespace App;\n\nclass Random\n{\n    public static function size(): int\n    {\n        return 1;\n    }\n}\n";
    const COUNTER: &str = "namespace App;\n\npublic class Counter\n{\n    public int one() => 1;\n}\n";
    const EDITED_COUNTER: &str = "namespace App;\n\npublic class Counter\n{\n    public int one() => 1;\n\n    public int two() => this.three();\n\n    public int three() => 3;\n}\n";
    let shape = [("app/App/Shape.sharp", SHAPE)];
    let mut with_stub = project(&shape);
    with_stub.add(File::new(
        Cow::Borrowed(b"stubs/Random.php"),
        FileType::External,
        None,
        Cow::Borrowed(STUB.as_bytes()),
    ));

    for (name, checked, first, first_refusal, second, second_refusal) in [
        (
            "a host's stub declares App\\Random",
            "app/App/Shape.sharp",
            project(&shape),
            vec!["Cannot find type `Sharp.Random`.", "`Random` names no class, and no namespace this file imports."],
            with_stub,
            vec!["`Random` has no `extern` line."],
        ),
        (
            "Counter edited",
            "app/App/Counter.sharp",
            project(&[("app/App/Counter.sharp", COUNTER)]),
            vec![],
            project(&[("app/App/Counter.sharp", EDITED_COUNTER)]),
            vec![],
        ),
    ] {
        let refusal =
            |compiled: &BTreeMap<String, Compilation>| outcomes(compiled)[checked].clone().err().unwrap_or_default();
        let service = |database: &Database<'static>| {
            IncrementalAnalysisService::new(
                database.read_only(),
                prelude,
                Settings::default(),
                ParserSettings::default(),
                Arc::clone(&PLUGIN_REGISTRY),
            )
            .recording_work()
        };
        let mut first = service(&first).keeping_scans();
        first.analyze().expect("the first analysis runs");
        let mut given = service(&second).with_scans(first.take_scans());
        given.analyze().expect("the analysis given the first one's scans runs");

        assert_eq!(refusal(&compile(&mut first, empty_stamp)), first_refusal, "{name}: the first analysis");
        let given_compiled = compile(&mut given, empty_stamp);
        let clean_compiled = compile(&mut analyzed(&second), empty_stamp);
        assert_eq!(refusal(&clean_compiled), second_refusal, "{name}: a clean analysis of the second's files");
        assert_eq!(outcomes(&given_compiled), outcomes(&clean_compiled), "{name}");
    }
}

/// Spec section 26: an extension of the file's namespace shadows the standard library's of the same name that fits
/// the same receiver, so the unchanged `Report`, whose `name.shout()` ran `Sharp.Text.Words`'s and returned its
/// `string`, is refused once `app/App/Loud.sharp` declares `App.Loud`'s `int` one on `string`, and compiles again
/// once it is removed or takes an `int`, in a one-off compile and under `mago analyze --watch`.
#[test]
fn a_compile_after_the_namespace_gains_or_loses_an_extension_that_shadows_a_default_one_matches_a_clean_compile() {
    let words = "namespace Sharp.Text;\n\npublic static class Words\n{\n    extension(string text)\n    {\n        public string shout() => text;\n    }\n}\n";
    let loud = |receiver: &str| {
        format!(
            "namespace App;\n\npublic static class Loud\n{{\n    extension({receiver} text)\n    {{\n        public int shout() => 1;\n    }}\n}}\n"
        )
    };
    let report = "namespace App;\n\npublic class Report\n{\n    public string text(string name) => name.shout();\n}\n";
    let alone = vec![
        ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Words.sharp", words.to_string()),
        ("app/App/Report.sharp", report.to_string()),
    ];
    let beside = |receiver: &str| {
        let mut files = alone.clone();
        files.push(("app/App/Loud.sharp", loud(receiver)));
        files
    };
    let (on_string, on_int) = (beside("string"), beside("int"));

    for diff in [false, true] {
        for (name, before, after, accepted) in [
            ("Loud added", &alone, &on_string, false),
            ("Loud removed", &on_string, &alone, true),
            ("Loud's receiver became string", &on_int, &on_string, false),
            ("Loud's receiver became int", &on_string, &on_int, true),
        ] {
            let (base, edited) = (shop_project(before), shop_project(after));

            let mut warm = analyzed_with(&base, Settings { diff, ..Settings::default() });
            compile(&mut warm, empty_stamp);
            warm.update_database(edited.read_only());
            warm.analyze_incremental(None).expect("the warm path runs");
            let warm_compiled = compile(&mut warm, empty_stamp);
            let clean_compiled = compile(&mut analyzed(&edited), empty_stamp);

            let row = format!("diff {diff}: {name}");
            assert_eq!(outcomes(&clean_compiled)["app/App/Report.sharp"].is_ok(), accepted, "{row}");
            assert_eq!(outcomes(&warm_compiled), outcomes(&clean_compiled), "{row}");
        }
    }

    let mut edited = on_int.clone();
    edited[2].1 = edited[2].1.replace("=> 1;", "=> 2;");
    let mut warm = analyzed(&shop_project(&on_int));
    warm.update_database(shop_project(&edited).read_only());
    warm.analyze_incremental(None).expect("the warm path runs");
    assert_eq!(
        warm.work().analyzed_files,
        HashSet::from_iter([FileId::new(b"app/App/Loud.sharp")]),
        "an edit to a member's body analyzes only its own file"
    );
}

/// An editor analyzes one file against the classes of its namespace too, so `Shape`'s bare `Random` is `App.Random`.
#[test]
fn one_file_analyzed_alone_names_the_class_of_its_namespace() {
    let database = project(&[("app/App/Shape.sharp", SHAPE), ("app/App/Random.sharp", RANDOM)]);
    let service = analyzed(&database);
    let shape = FileId::new(b"app/App/Shape.sharp");

    assert_eq!(messages(&service.analyze_file(shape)), Vec::<String>::new());
    assert_eq!(messages(&service.analyze_file_with_artifacts(shape).expect("the file exists").0), Vec::<String>::new());
}

/// Spec section 23: once `App.Position` and `App.Environment` take the short names, a file reaches the standard
/// classes through an aliased import, and compiles.
#[test]
fn a_standard_class_its_namespace_shadows_compiles_through_an_aliased_import() {
    let position =
        "namespace App;\n\npublic class Position\n{\n    public Position(public string title { get; }) { }\n}\n";
    let environment = "namespace App;\n\npublic class Environment\n{\n    public int level() => 1;\n}\n";
    let fixed = "namespace App;\n\nimport Sharp.System.Environment as SharpEnvironment;\nimport Sharp.Position as SharpPosition;\n\npublic class Fixed\n{\n    public string here() => SharpPosition.current().directory;\n\n    public string file() => SharpPosition.current().file;\n\n    public int line() => SharpPosition.current().line;\n\n    public string caller() => SharpPosition.current().function;\n\n    public string folder(SharpEnvironment environment) => environment.currentDirectory();\n\n    public string title(Position position) => position.title;\n\n    public int level(Environment environment) => environment.level();\n}\n";
    let database = project(&[
        ENVIRONMENT,
        ("app/App/Position.sharp", position),
        ("app/App/Environment.sharp", environment),
        ("app/App/Fixed.sharp", fixed),
    ]);
    let mut service = analyzed(&database);

    assert_eq!(messages(&service.analyze_file(FileId::new(b"app/App/Fixed.sharp"))), Vec::<String>::new());
    let compiled = compile(&mut service, empty_stamp);
    let fixed = &outcomes(&compiled)["app/App/Fixed.sharp"];
    assert!(fixed.is_ok(), "the aliased imports compile: {fixed:?}");
}

/// Only a class named like a default class changes what a bare name means, so adding another class to `App`
/// analyzes only its own file under `mago analyze --watch`.
#[test]
fn a_class_named_like_no_default_class_leaves_the_other_files_of_its_namespace_unanalyzed() {
    let base = project(&[("app/App/Shape.sharp", SHAPE)]);
    let edited = project(&[("app/App/Shape.sharp", SHAPE), ("app/App/Order.sharp", ORDER)]);

    let mut warm = analyzed(&base);
    warm.update_database(edited.read_only());
    warm.analyze_incremental(None).expect("the warm path runs");

    assert_eq!(warm.work().analyzed_files, HashSet::from_iter([FileId::new(b"app/App/Order.sharp")]));
}

/// A file whose bare `Position` means `Sharp.Position` lists the files that would declare `App.Position` in its
/// folder as inputs, stamped absent, so adding one makes its compiled file stale. A package file leaves them to
/// `composer.lock`, as the rest of its package.
#[test]
fn a_default_class_name_lists_the_files_its_namespace_would_declare_it_in_as_absent_inputs() {
    let here =
        "namespace App;\n\npublic class Here\n{\n    public string folder() => Position.current().directory;\n}\n";
    let packaged = "vendor/acme/shapes/src/Here.sharp";
    let database =
        project(&[("app/App/Here.sharp", here), (packaged, &here.replace("namespace App;", "namespace Acme;"))]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));

    assert_eq!(input_paths(accepted_inputs(&compiled, packaged)), [packaged]);

    let inputs = inputs(accepted_inputs(&compiled, "app/App/Here.sharp"));
    assert_eq!(
        inputs.iter().map(|input| String::from_utf8_lossy(&input.path)).collect::<Vec<_>>(),
        ["app/App/Here.sharp", "app/App/Module.sharp", "app/App/Position.php", "app/App/Position.sharp"]
    );
    for input in &inputs[2..4] {
        assert_eq!((input.size, input.mtime_ns, input.hash), (0, 0, [0; 16]), "{input:?} is stamped absent");
    }
}

/// A project with a `.sharphtml` file lists the file a view of the class's name would be in beside the others, so
/// adding the view makes the compiled file stale, and a project with none lists no such file.
#[test]
fn a_project_with_a_view_lists_the_view_file_a_default_class_would_be_declared_in_as_an_absent_input() {
    let here =
        "namespace App;\n\npublic class Here\n{\n    public string folder() => Position.current().directory;\n}\n";
    let database = project(&[("app/App/Here.sharp", here), ("app/App/Card.sharphtml", "<p>Card</p>\n")]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));

    let inputs = inputs(accepted_inputs(&compiled, "app/App/Here.sharp"));
    let paths = inputs.iter().map(|input| String::from_utf8_lossy(&input.path).into_owned()).collect::<Vec<_>>();
    assert!(paths.contains(&"app/App/Position.sharphtml".to_string()), "{paths:?}");
}

/// Spec section 26 applies an extension of the file's namespace with no import, so a file whose code reaches an
/// extension, the standard library's included, lists its folder's listing and each `.sharp` file in its folder as
/// inputs, and nothing below it or in another language. A file that reaches no extension lists neither, and a
/// package file leaves them to `composer.lock`. A collection's member, the standard library's, is the collection's
/// own, which no extension of the namespace replaces, so a file that reaches only those lists neither.
#[test]
fn a_file_whose_code_reaches_an_extension_lists_the_sharp_files_of_its_folder_as_inputs() {
    let words = "namespace Sharp.Text;\n\npublic static class Words\n{\n    extension(string text)\n    {\n        public string shout() => text;\n    }\n}\n";
    let report = "namespace App;\n\npublic class Report\n{\n    public string text(string name) => name.shout();\n}\n";
    let plain = "namespace App;\n\npublic class Plain\n{\n    public string text(string name) => name;\n}\n";
    let listed = "namespace App;\n\npublic class Listed\n{\n    public int size(List<int> ids)\n    {\n        let grown = ids;\n        grown.add(1);\n        return grown.count();\n    }\n}\n";
    let packaged = "vendor/acme/shapes/src/Report.sharp";
    let database = project(&[
        (
            "vendor/heyjordanparker/php-sharp-composer/library/Sharp/ListMembers.sharp",
            include_str!("../../../../composer/library/Sharp/ListMembers.sharp"),
        ),
        ("app/App/Listed.sharp", listed),
        ("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text/Words.sharp", words),
        ("app/App/Report.sharp", report),
        ("app/App/Plain.sharp", plain),
        ("app/App/Model.php", "<?php\n\nnamespace App;\n\nclass Model\n{\n}\n"),
        ("app/App/Deep/Inner.sharp", "namespace App.Deep;\n\npublic class Inner\n{\n}\n"),
        (packaged, &report.replace("namespace App;", "namespace Acme;")),
    ]);

    let compiled = compile(&mut analyzed(&database), database_stamp(&database));

    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/App/Report.sharp")),
        [
            "app/App/*.sharp",
            "app/App/Listed.sharp",
            "app/App/Module.sharp",
            "app/App/Plain.sharp",
            "app/App/Report.sharp"
        ]
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/App/Plain.sharp")),
        ["app/App/Module.sharp", "app/App/Plain.sharp"]
    );
    assert_eq!(
        input_paths(accepted_inputs(&compiled, "app/App/Listed.sharp")),
        ["app/App/Listed.sharp", "app/App/Module.sharp"]
    );
    assert_eq!(input_paths(accepted_inputs(&compiled, packaged)), [packaged]);
}

/// An edit solves the library summaries a project body reaches, and no other, and each project body has the effects a
/// solve over every library summary gives it.
#[test]
fn an_edit_solves_only_the_library_summaries_a_project_body_reaches() {
    let part = |number: usize, body: &str| {
        (
            format!("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Part{number}.sharp"),
            format!(
                "namespace Sharp;\n\npublic class Part{number}\n{{\n    public static int value() => {body};\n}}\n"
            ),
        )
    };
    let library = [part(0, "Part1.value() + 1"), part(1, "1"), part(2, "2")];
    let library: Vec<(&str, &str)> = library.iter().map(|(name, source)| (name.as_str(), source.as_str())).collect();
    let app = (
        "app/Order.sharp",
        "namespace App;\n\nimport Sharp.Part0;\n\npublic class Order\n{\n    public int total()\n    {\n        return Part0.value();\n    }\n}\n",
    );
    let bytes = analyzed(&project(&library))
        .library_codex(|issues| issues)
        .expect("the library compiles")
        .encode("1.2.3", [0; 16])
        .expect("the codex encodes");
    let codex = Arc::new(LibraryCodex::decode(&bytes, "1.2.3").expect("the codex decodes").0);

    let mut service = IncrementalAnalysisService::new(
        project(&[app]).read_only(),
        prelude,
        Settings::default(),
        ParserSettings::default(),
        Arc::clone(&PLUGIN_REGISTRY),
    )
    .with_library(Some(codex));
    service.analyze().expect("the analysis runs");
    let reached = |effects: &mago_analyzer::effects::Effects| {
        let mut parts: Vec<String> = effects
            .bodies()
            .filter_map(|body| match body {
                mago_analyzer::effects::Body::Method(class, _) => Some(class.to_string()),
                _ => None,
            })
            .filter(|class| class.starts_with("Sharp\\Part"))
            .collect();
        parts.sort();
        parts
    };
    let total = |effects: &mago_analyzer::effects::Effects, codebase: &CodebaseMetadata| {
        effects.function_effects(codebase, &FunctionLikeIdentifier::Method(word("App\\Order"), word("total")))
    };

    let (effects, codebase) = (service.effects(), service.codebase());
    assert_eq!(reached(effects), ["Sharp\\Part0", "Sharp\\Part1"]);

    let mut every = analyzed(&project(&[library[0], library[1], library[2], app]));
    every.analyze().expect("the analysis runs");

    assert_eq!(total(effects, codebase), total(every.effects(), every.codebase()));
    assert!(total(effects, codebase).is_some());
}

/// Spec section 5: a class or a member with no modifier is not `public`, so a save that writes `public`, or takes it
/// away, reports what a first build of the edit reports.
#[test]
fn a_save_that_changes_only_a_visibility_reports_what_a_first_build_reports() {
    let price = |class: &str, method: &str| {
        format!("namespace App;\n\n{class}class Price\n{{\n    {method}int cents() => 2;\n}}\n")
    };
    let test = "namespace Tests;\n\nimport App.Price;\n\npublic class PriceTest\n{\n    public int cents() => new Price().cents();\n}\n";
    let files = |(class, method): (&str, &str)| {
        let price = price(class, method);

        project(&[("app/Price.sharp", price.as_str()), ("tests/PriceTest.sharp", test)])
    };

    for (before, after) in [
        (("", "public "), ("public ", "public ")),
        (("public ", "public "), ("", "public ")),
        (("public ", ""), ("public ", "public ")),
        (("public ", "public "), ("public ", "")),
    ] {
        let mut warm = analyzed(&files(before));
        let edit = files(after);
        warm.update_database(edit.read_only());
        let found = messages(&warm.analyze_incremental(None).expect("the warm path runs").issues);
        let mut fresh = analyzed_for_lowering(&edit);

        assert_eq!(found, messages(&fresh.analyze().expect("the analysis runs").issues), "{before:?} {after:?}");
    }
}

/// A save whose file references what it did before takes the reference graph as it is, and one that references
/// something else merges into it, each with the errors of a clean compile.
#[test]
fn an_edit_that_references_what_it_did_merges_no_reference_graph() {
    let cart = |body: &str| {
        format!(
            "namespace App;\n\npublic class Cart\n{{\n    private int rate() => 2;\n\n    public int total()\n    {{\n{body}    }}\n}}\n"
        )
    };
    let files = |body: &str| project(&[("app/Cart.sharp", cart(body).as_str())]);
    let mut earlier = analyzed(&files("        return this.rate();\n"));
    compile(&mut earlier, empty_stamp);
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());

    let edits = [
        ("\n        return this.rate();\n", 0),
        ("\n        return this.rate() + 1;\n", 0),
        ("        return 3;\n", 1),
    ];
    for (body, merges) in edits {
        let edited = files(body);
        let mut later = restored(&earlier, &objects, &edited);
        let result = later.analyze_incremental(None).expect("the recheck runs");

        assert_eq!(later.work().reference_merges, merges, "merges after {body:?}");
        let clean = analyzed(&edited).analyze().expect("the clean analysis runs");
        assert_eq!(messages(&result.issues), messages(&clean.issues), "errors after {body:?}");
        earlier = later;
    }
}

/// A save opens the state of the file it changed and of what its edit reaches, and no other.
#[test]
fn a_blank_line_save_opens_the_changed_file_s_state_alone() {
    let files: Vec<(String, String)> = (0..100u32)
        .map(|at| {
            let name = format!("app/Shop/Line{at}.sharp");
            // Each calls the next, so no file holds an issue of its own.
            let next = (at + 1).rem_euclid(100);
            let count = format!("internal int count() => new Line{next}().count();");
            let text = format!("namespace App.Shop;\n\ninternal class Line{at}\n{{\n    {count}\n}}\n");
            (name, text)
        })
        .collect();
    let moved = format!("\n{}", files[7].1);
    let database = |edited: &str| {
        let files: Vec<(&str, &str)> = files
            .iter()
            .enumerate()
            .map(|(at, (name, text))| (name.as_str(), if at == 7 { edited } else { text.as_str() }))
            .collect();
        wide_project_of(&files)
    };
    let first = analyzed(&database(&files[7].1));
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let mut later = restored(&first, &objects, &database(&moved));
    let result = later.analyze_incremental(None).expect("the save's recheck runs");

    let messages: Vec<String> = result.issues.iter().map(|issue| issue.message.clone()).collect();
    assert_eq!(messages, Vec::<String>::new(), "the project has issues, so their files would open");
    assert_eq!(later.opened_states(), ["app/Shop/Line7.sharp"]);

    let before = first.persist(b"key", 0, &objects).expect("the state is stored").expect("the service holds state");
    let after = later.persist(b"key", 0, &objects).expect("the save is stored").expect("the service holds state");
    assert_eq!(later.opened_states(), ["app/Shop/Line7.sharp"], "storing the save opened a state");
    let parts = |root| -> std::collections::BTreeMap<Vec<u8>, mago_objects::ObjectId> {
        let tree = objects.read_tree(root).expect("the stored tree reads");
        tree.iter()
            .filter(|(name, ..)| name.len() == 16 && name.iter().all(u8::is_ascii_hexdigit))
            .map(|(name, _, id)| (name.to_vec(), id))
            .collect()
    };
    let (before, after) = (parts(before), parts(after));
    let written: Vec<&Vec<u8>> = after.keys().filter(|name| before.get(*name) != after.get(*name)).collect();
    let changed = format!("{:016x}", FileId::new(b"app/Shop/Line7.sharp").as_u64()).into_bytes();
    assert_eq!(written, [&changed], "the parts the save wrote");
    assert_eq!(after.len(), before.len());
}

#[test]
fn a_save_that_gives_up_a_name_stores_what_a_first_build_stores() {
    let class = |name: &str| format!("namespace App.Shop;\n\ninternal class {name}\n{{\n}}\n");
    let user = "namespace App.Shop;\n\ninternal class User\n{\n    internal Twin make() => new Twin();\n}\n";
    let files = [
        ("app/Shop/A.sharp", class("Twin")),
        ("app/Shop/B.sharp", class("Twin")),
        ("app/Shop/User.sharp", user.to_string()),
    ];
    let database = |files: &[(&str, String)]| {
        let files: Vec<(&str, &str)> = files.iter().map(|(name, text)| (*name, text.as_str())).collect();
        wide_project_of(&files)
    };
    let store = tempfile::tempdir().unwrap();
    let objects = mago_objects::Objects::at(store.path());
    let held = |service: &IncrementalAnalysisService, database: &Database<'static>| {
        let mut again = restored(service, &objects, database);
        let result = again.analyze_incremental(None).expect("the stored state rechecks");
        let mut issues: Vec<String> = result.issues.iter().map(|issue| issue.message.clone()).collect();
        issues.sort();

        issues
    };
    let renamed = |at: usize| {
        let mut files = files.clone();
        files[at].1 = class("Other");
        files.to_vec()
    };
    let without = |at: usize| {
        let mut files = files.to_vec();
        files.remove(at);
        files
    };

    for (edit, saved) in [
        ("the first owner gives the name up", renamed(0)),
        ("the second declaration goes", renamed(1)),
        ("the first owner is removed", without(0)),
        ("the second declaring file is removed", without(1)),
    ] {
        let saved = database(&saved);
        let mut later = restored(&analyzed(&database(&files)), &objects, &saved);
        later.analyze_incremental(None).expect("the save's recheck runs");

        assert_eq!(held(&later, &saved), held(&analyzed(&saved), &saved), "{edit}");
    }
}
