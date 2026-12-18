#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_database::Database;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_extension_api::Value;
use mago_extension_api::WorkerError;
use mago_extension_api::WorkerRequestHandler;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_php_version::PHPVersion;
use mago_syntax::settings::ParserSettings;

use crate::common;

const RETURN_TYPE_SOURCE: &str = "<?php

declare(strict_types=1);

function external_function(): mixed
{
    return null;
}

function take_string(string $value): void {}

take_string(external_function());
";

const SIGNATURE_SOURCE: &str = "<?php

declare(strict_types=1);

function collect(array $value): mixed
{
    return null;
}

function take_string(string $value): void {}

take_string(collect('function'));
";

const ASSERTION_SOURCE: &str = "<?php

declare(strict_types=1);

function external_assert_string(mixed $value): void {}

function take_string(string $value): void {}

/** @var mixed $asserted */
$asserted = 'asserted';
external_assert_string($asserted);
take_string($asserted);
";

const INITIALIZER_SOURCE: &str = "<?php

declare(strict_types=1);

final class Attribute
{
    public const int TARGET_METHOD = 4;

    public function __construct(public int $flags = 0) {}
}

#[Attribute(Attribute::TARGET_METHOD)]
final class FrameworkInitializer {}

final class ExternalResult {}

class FrameworkTestCase
{
    protected ExternalResult $framework;

    #[FrameworkInitializer]
    protected function setUp(): void
    {
        $this->framework = new ExternalResult();
    }

    public function getFramework(): ExternalResult
    {
        return $this->framework;
    }
}

final class ManagedTestCase extends FrameworkTestCase
{
    private ExternalResult $lifecycle;

    public function __construct() {}

    #[FrameworkInitializer]
    protected function setUp(): void
    {
        parent::setUp();
        $this->lifecycle = new ExternalResult();
    }

    public function getLifecycle(): ExternalResult
    {
        return $this->lifecycle;
    }
}

(new ManagedTestCase())->getLifecycle();
";

const FILTER_SOURCE: &str = "<?php

declare(strict_types=1);

// issue-filter-batch-proof
function known_function(): void {}

filtered_missing();
retained_missing();
";

#[test]
fn the_unchanged_worker_answers_every_request() {
    assert_eq!(analyze(RETURN_TYPE_SOURCE, &[]).len(), 0);
    assert_eq!(analyze(SIGNATURE_SOURCE, &[]).len(), 0);
    assert_eq!(analyze(ASSERTION_SOURCE, &[]).len(), 0);
    assert_eq!(analyze(FILTER_SOURCE, &FILTER_SWITCHES).len(), 1);
}

#[test]
fn a_message_of_another_protocol_is_refused() {
    assert!(!analyze_corrupted(RETURN_TYPE_SOURCE, &[], foreign_protocol).is_empty());
}

#[test]
fn a_type_comparison_batch_of_no_comparisons_is_refused() {
    assert!(!analyze_corrupted(RETURN_TYPE_SOURCE, &[], empty_comparison).is_empty());
}

#[test]
fn a_signature_naming_a_parameter_with_no_variable_name_is_refused() {
    assert!(!analyze_corrupted(SIGNATURE_SOURCE, &[], signature_name).is_empty());
}

#[test]
fn an_assertion_answer_that_asserts_nothing_is_refused() {
    assert!(!analyze_corrupted(ASSERTION_SOURCE, &[], empty_assertion).is_empty());
}

#[test]
fn a_class_initializer_that_is_no_method_name_is_refused() {
    let accepted = analyze(INITIALIZER_SOURCE, &[]);
    let refused = analyze_corrupted(INITIALIZER_SOURCE, &[], initializer_name);

    assert_ne!(accepted, refused);
}

#[test]
fn an_issue_filter_removing_one_issue_twice_fails_the_analysis() {
    let error = run(&[("src/invocation.php", FILTER_SOURCE)], &FILTER_SWITCHES, INVOCATION_WORKER, Some(filter_order))
        .expect_err("the analysis fails");
    assert!(error.contains("strictly increasing"), "{error}");
}

const INVOCATION_WORKER: &str = "analyzer-invocation-worker.php";

fn kind(response: &[Value]) -> Option<i64> {
    match response.get(1) {
        Some(Value::Int(kind)) => Some(*kind),
        _ => None,
    }
}

fn foreign_protocol(mut response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) == Some(0x8002) {
        response[0] = Value::String(b"linter".to_vec());
    }

    Ok(response)
}

fn empty_comparison(response: Vec<Value>, handler: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) == Some(0x8002) {
        handler.handle(&[response[0].clone(), Value::Int(16), Value::Int(0)]).map_err(|message| {
            WorkerError::Remote { host: "acme".to_owned(), message: String::from_utf8_lossy(&message).into_owned() }
        })?;
    }

    Ok(response)
}

fn signature_name(response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) != Some(0x800C) {
        return Ok(response);
    }

    Ok(response
        .into_iter()
        .map(|value| if value == Value::String(b"$value".to_vec()) { Value::String(b"$".to_vec()) } else { value })
        .collect())
}

fn empty_assertion(response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) != Some(0x8012) {
        return Ok(response);
    }

    Ok(vec![response[0].clone(), Value::Int(0x8012), Value::Bool(true), Value::Int(0), Value::Int(0), Value::Int(0)])
}

fn initializer_name(response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) != Some(0x8011) {
        return Ok(response);
    }

    Ok(vec![response[0].clone(), Value::Int(0x8011), Value::Int(1), Value::String(b"not-a-method".to_vec())])
}

fn filter_order(mut response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) == Some(0x800F) {
        response.truncate(response.len() - 3);
        response.extend([Value::Int(2), Value::Int(2), Value::Int(1), Value::Int(1)]);
    }

    Ok(response)
}

const FILTER_SWITCHES: [&str; 2] = ["MAGO_INVOCATION_FUNCTION_ONLY", "MAGO_INVOCATION_ISSUE_FILTER"];

fn analyze(source: &str, switches: &[&str]) -> Vec<String> {
    try_analyze(source, switches).expect("the analysis completes")
}

fn analyze_with(source: &str, switches: &[&str], worker: &str) -> Vec<String> {
    try_analyze_with(source, switches, worker).expect("the analysis completes")
}

fn try_analyze(source: &str, switches: &[&str]) -> Result<Vec<String>, String> {
    try_analyze_with(source, switches, "analyzer-invocation-worker.php")
}

fn try_analyze_with(source: &str, switches: &[&str], worker: &str) -> Result<Vec<String>, String> {
    run_files(&[("src/invocation.php", source)], switches, worker).map(|observation| observation.issues)
}

fn analyze_corrupted(source: &str, switches: &[&str], corruption: common::Corruption) -> Vec<String> {
    run(&[("src/invocation.php", source)], switches, INVOCATION_WORKER, Some(corruption))
        .expect("the analysis completes")
        .issues
}

fn run(
    files: &[(&'static str, &str)],
    switches: &[&str],
    worker: &str,
    corruption: Option<common::Corruption>,
) -> Result<Observation, String> {
    run_files_with_plugins(files, switches, worker, &[], false, corruption)
}

#[derive(Debug)]
struct Observation {
    issues: Vec<String>,
    audit: Vec<String>,
}

fn run_files(files: &[(&'static str, &str)], switches: &[&str], worker: &str) -> Result<Observation, String> {
    run_files_with_plugins(files, switches, worker, &[], false, None)
}

fn run_files_with_plugins(
    files: &[(&'static str, &str)],
    switches: &[&str],
    worker: &str,
    enabled_plugins: &[String],
    disable_defaults: bool,
    corruption: Option<common::Corruption>,
) -> Result<Observation, String> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let temporary = tempfile::tempdir().expect("temporary directory");
    let audit = temporary.path().join("invocations.txt");
    std::fs::write(&audit, []).expect("audit file");
    let mut environment = vec![("MAGO_INVOCATION_AUDIT_LOG", audit.to_str().expect("a UTF-8 path"))];
    environment.extend(switches.iter().map(|switch| (*switch, "1")));
    let mut host = common::host(
        &repository.join("composer/tests/Sdk/Fixtures").join(worker),
        common::NO_DEADLINE,
        common::NO_DEADLINE,
        &environment,
    );
    if let Some(corruption) = corruption {
        host = Box::new(common::Corrupted { host, corruption });
    }
    let external = ExternalAnalyzer::initialize([host], PHPVersion::PHP85, enabled_plugins, disable_defaults)
        .expect("the worker registers");
    let mut registry = PluginRegistry::with_library_providers();
    registry.set_external_analyzer(Arc::new(ExternalAnalyzerHandle::ready(external)));

    let mut database = Database::new(common::database_configuration("/wire-proof", vec![Cow::Borrowed(b"src")]));
    for (file, source) in files {
        database.add(File::new(
            Cow::Borrowed(file.as_bytes()),
            FileType::Host,
            None,
            Cow::Owned(source.as_bytes().to_vec()),
        ));
    }
    let mut settings = Settings::new(PHPVersion::PHP85);
    settings.find_unused_parameters = false;
    settings.check_property_initialization = true;
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        settings,
        ParserSettings::default(),
        Arc::new(registry),
    );

    let result = service.analyze().map_err(|error| error.to_string())?;
    let issues = result.issues.iter().map(|issue| issue.message.clone()).collect();
    let audit = std::fs::read_to_string(&audit).expect("the audit log").lines().map(str::to_owned).collect();

    Ok(Observation { issues, audit })
}

/// Each type PHP code writes, and the type an external analyzer receives for it.
const ECHOED_TYPES: [(&str, &str); 12] = [
    ("list<list<int>>", "list<list<int>>"),
    ("iterable<int, string>", "iterable<int, string>"),
    ("array<string, int>", "array<string, int>"),
    ("Closure(int): string", "(closure(int): string)"),
    ("int<1, 5>", "int<1, 5>"),
    ("non-empty-string", "non-empty-string"),
    ("array{a: int, b?: string}", "array{'a': int, 'b'?: string}"),
    ("int|string|null", "int|null|string"),
    ("'a'|'b'", "string('a')|string('b')"),
    ("Status", "enum(Status)"),
    ("class-string<Status>", "class-string<enum(Status)>"),
    ("Status|null", "enum(Status)|null"),
];

fn echo_source(types: &[String]) -> String {
    let mut source = String::from(
        "<?php\n\ndeclare(strict_types=1);\n\nenum Status: string { case Open = 'open'; }\n\nfunction echo_type(mixed $value): string {}\n\n/** @param 'x' $_x */\nfunction expect(string $_x): void {}\n",
    );
    for (index, ty) in types.iter().enumerate() {
        source.push_str(&format!(
            "\n/** @param {ty} $v */\nfunction probe_{index}(mixed $v): void\n{{\n    expect(echo_type($v));\n}}\n"
        ));
    }

    source
}

fn echoed(types: &[String]) -> Vec<String> {
    let messages = analyze_with(&echo_source(types), &[], "analyzer-echo-worker.php");

    messages
        .iter()
        .filter_map(|message| message.split("but found `string('").nth(1))
        .map(|rest| rest.trim_end_matches("')`.").to_owned())
        .collect()
}

#[test]
fn an_external_analyzer_receives_each_type_as_its_code_writes_it() {
    let types = ECHOED_TYPES.iter().map(|(ty, _)| (*ty).to_owned()).collect::<Vec<_>>();

    assert_eq!(echoed(&types), ECHOED_TYPES.iter().map(|(_, echoed)| (*echoed).to_owned()).collect::<Vec<_>>());
}

#[test]
fn an_external_analyzer_receives_a_type_nested_seventy_two_levels_deep() {
    let nesting = "$v = [$v];\n    ".repeat(72);
    let source = format!(
        "<?php\n\ndeclare(strict_types=1);\n\nfunction echo_type(mixed $value): string {{}}\n\n/** @param 'x' $_x */\nfunction expect(string $_x): void {{}}\n\nfunction deep(): void\n{{\n    $v = 1;\n    {nesting}expect(echo_type($v));\n}}\n"
    );
    let messages = analyze_with(&source, &[], "analyzer-echo-worker.php");
    let deep = format!("{}int(1){}", "list{".repeat(72), "}".repeat(72));

    assert!(messages.iter().any(|message| message.contains(&deep)), "{messages:?}");
}

const ECHO_FUNCTION: (&str, &str) =
    ("src/Tools/echo_type.php", "<?php\n\nfunction echo_type(mixed $value): string\n{\n    return '';\n}\n");
const ECHO_NAMESPACE: (&str, &str) = ("src/Tools/Tally.php", "<?php\n\nnamespace Tools;\n\nfinal class Tally\n{\n}\n");
const ECHO_EXTERNS: (&str, &str) = ("src/Externs.sharp", "namespace Demo;\n\nextern namespace Tools for echo_type;\n");

#[test]
fn an_external_analyzer_receives_a_map_and_a_set_a_php_function_takes_as_php_gives_them() {
    let probe = (
        "src/Probe.sharp",
        "namespace Demo;\n\nimport Tools;\n\nextern Tools.echo_type uses none;\n\npublic class Probe\n{\n    public static string run(Map<string, int> map, Set<int> set, List<int> list)\n    {\n        Tools.echo_type(map);\n        Tools.echo_type(set);\n        Tools.echo_type(list);\n        return \"\";\n    }\n}\n",
    );
    let observation = run_files(&[ECHO_FUNCTION, ECHO_NAMESPACE, ECHO_EXTERNS, probe], &[], "analyzer-echo-worker.php")
        .expect("completes");
    assert_eq!(observation.issues, Vec::<String>::new());
    assert_eq!(observation.audit, ["array<string, int>", "list<int>", "list<int>"]);
}

/// A worker's `Sharp\Map<K, V>` and `Sharp\Set<T>` are the `Map<K, V>` and the `Set<T>` PHP# declares, so the value a
/// provider returns for a plain PHP method assigns to a local of that type.
#[test]
fn a_worker_that_returns_a_map_or_a_set_gives_the_map_or_set_php_sharp_declares() {
    let tools = (
        "src/Tools.php",
        "<?php\n\nnamespace Demo;\n\nfinal class Tools\n{\n    public static function make_map(): array\n    {\n        return [];\n    }\n\n    public static function make_set(): array\n    {\n        return [];\n    }\n}\n",
    );
    let externs = ("src/Externs.sharp", "namespace Demo;\n\nextern Tools uses none;\n");
    let holder = (
        "src/Holder.sharp",
        "namespace Demo;\n\npublic class Holder\n{\n    public static void run()\n    {\n        Map<string, int> map = Tools.make_map();\n        Set<int> set = Tools.make_set();\n    }\n}\n",
    );

    let observation =
        run_files(&[tools, externs, holder], &[], "analyzer-collection-worker.php").expect("the analysis completes");

    assert_eq!(observation.issues, Vec::<String>::new());
}

fn owners_source(class: &str, methods: &[(&str, bool)]) -> String {
    let mut source = format!("<?php\n\ndeclare(strict_types=1);\n\nfinal class {class}\n{{\n");
    for (method, owned) in methods {
        if *owned {
            source.push_str("    #[Owner]\n");
        }
        source.push_str(&format!("    public function {method}(): void {{}}\n"));
    }
    source.push_str("}\n");

    source
}

fn owners_database(sources: &[(&'static str, String)]) -> Database<'static> {
    let mut database = Database::new(common::database_configuration("/reads-proof", vec![Cow::Borrowed(b"src")]));
    database.add(File::new(
        Cow::Borrowed(b"src/Owner.php".as_slice()),
        FileType::Host,
        None,
        Cow::Borrowed(b"<?php\n\nfinal class Owner {}\n".as_slice()),
    ));
    for (file, source) in sources {
        database.add(File::new(
            Cow::Borrowed(file.as_bytes()),
            FileType::Host,
            None,
            Cow::Owned(source.as_bytes().to_vec()),
        ));
    }

    database
}

/// An edit that changes what a worker's metadata query answers analyzes the files whose hooks asked it again, and an
/// edit that leaves the answer alike analyzes only the file it edited.
#[test]
fn an_edit_analyzes_the_files_of_a_worker_again_only_when_its_metadata_query_answers_differently() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let audit = temporary.path().join("analyzed.txt");
    let registry = reads_registry(&audit, &[]);

    let owned = |extra: &[(&'static str, bool)]| {
        let mut methods = vec![("run", true)];
        methods.extend_from_slice(extra);
        owners_source("Owned", &methods)
    };
    let sources = |edited: String| {
        [
            ("src/Edited.php", edited),
            ("src/Owned.php", owned(&[])),
            ("src/Other.php", owners_source("Other", &[("total", false)])),
        ]
    };
    let compile = |sources: &[(&'static str, String)]| owners_database(sources);

    let mut service = IncrementalAnalysisService::new(
        compile(&sources(owners_source("Edited", &[("total", false)]))).read_only(),
        Default::default,
        Settings::new(PHPVersion::PHP85),
        ParserSettings::default(),
        Arc::new(registry),
    );
    service.analyze().expect("the first analysis completes");
    let analyzed = || {
        let mut files =
            std::fs::read_to_string(&audit).expect("the audit log").lines().map(str::to_owned).collect::<Vec<_>>();
        std::fs::write(&audit, []).expect("the audit log clears");
        files.sort();
        files
    };
    let first = analyzed();
    assert_eq!(first.len(), 4, "{first:?}");

    let edited = FileId::new(b"src/Edited.php");
    service.update_database(
        compile(&sources(owners_source("Edited", &[("total", false), ("subtotal", false)]))).read_only(),
    );
    service.analyze_incremental(Some(&[edited])).expect("the second analysis completes");
    assert_eq!(analyzed(), ["src/Edited.php"], "a method with no `#[Owner]` leaves the answer alike");

    service.update_database(compile(&sources(owners_source("Edited", &[("total", true)]))).read_only());
    service.analyze_incremental(Some(&[edited])).expect("the third analysis completes");
    let third = analyzed();
    assert!(
        third.len() > 1,
        "a method that gains `#[Owner]` changes the answer, so the files that asked it run again: {third:?}"
    );
}

fn reads_registry(audit: &Path, switches: &[&str]) -> PluginRegistry {
    reads_registry_corrupted(audit, switches, None)
}

fn reads_registry_corrupted(audit: &Path, switches: &[&str], corruption: Option<common::Corruption>) -> PluginRegistry {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    std::fs::write(audit, []).expect("audit file");
    let mut environment = vec![("MAGO_INVOCATION_AUDIT_LOG", audit.to_str().expect("a UTF-8 path"))];
    environment.extend(switches.iter().map(|switch| (*switch, "1")));
    let mut host = common::host(
        &repository.join("composer/tests/Sdk/Fixtures/analyzer-reads-worker.php"),
        common::NO_DEADLINE,
        common::NO_DEADLINE,
        &environment,
    );
    if let Some(corruption) = corruption {
        host = Box::new(common::Corrupted { host, corruption });
    }
    let external = ExternalAnalyzer::initialize([host], PHPVersion::PHP85, &[], false).expect("the worker registers");
    let mut registry = PluginRegistry::with_library_providers();
    registry.set_external_analyzer(Arc::new(ExternalAnalyzerHandle::ready(external)));

    registry
}

/// A worker that asks a metadata query of a codebase from an earlier analysis is refused, as it is for any message
/// mago can't read.
#[test]
fn a_metadata_query_of_an_earlier_analysis_is_refused() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let audit = temporary.path().join("analyzed.txt");
    let registry = reads_registry(&audit, &["MAGO_READS_STALE"]);
    let files = |extra: &[(&'static str, bool)]| {
        let mut methods = vec![("total", false)];
        methods.extend_from_slice(extra);
        STALE_FILES.map(|file| (file, owners_source("Subject", &methods))).to_vec()
    };
    let mut service = IncrementalAnalysisService::new(
        owners_database(&files(&[])).read_only(),
        Default::default,
        Settings::new(PHPVersion::PHP85),
        ParserSettings::default(),
        Arc::new(registry),
    );
    service.analyze().expect("the first analysis completes");

    service.update_database(owners_database(&files(&[("subtotal", false)])).read_only());
    let error = service.analyze();

    assert!(error.is_err(), "the worker's query names an analysis that ended");
}

const STALE_FILES: [&str; 12] = [
    "src/F0.php",
    "src/F1.php",
    "src/F2.php",
    "src/F3.php",
    "src/F4.php",
    "src/F5.php",
    "src/F6.php",
    "src/F7.php",
    "src/F8.php",
    "src/F9.php",
    "src/F10.php",
    "src/F11.php",
];

const SHELF: (&str, &str) = (
    "src/App/Shelf.sharp",
    "namespace App;\n\npublic class Shelf\n{\n    public Map<string, int> stock { get; set; } = [:];\n\n    public Map<string, int> counts(Set<string> tags)\n    {\n        return this.stock;\n    }\n}\n",
);

const LEVEL: (&str, &str) =
    ("src/App/Level.sharp", "namespace App;\n\npublic enum Level : int\n{\n    case Low = 1;\n}\n");

const SINK: (&str, &str) = (
    "src/Lib/Sink.php",
    "<?php\n\nnamespace Lib;\n\nfinal class Sink\n{\n    public const LIMITS = ['shelf' => 1];\n\n    /**\n     * @param array<string, int> $items\n     */\n    public static function take(array $items): int\n    {\n        return $items === [] ? 0 : 1;\n    }\n}\n\nconst LIMIT = 3;\n",
);

const FAMILY: (&str, &str) = (
    "src/Family.php",
    "<?php\n\nclass Base\n{\n    public function run(): void {}\n}\n\nfinal class Child extends Base\n{\n    public function stop(): void {}\n}\n\nfinal class Other\n{\n    public function idle(): void {}\n}\n",
);

#[test]
fn a_worker_reads_each_declaration_as_the_code_of_its_file_sees_it() {
    let observation =
        run_files(&[SHELF, LEVEL, SINK, FAMILY, ("src/Probe.php", "<?php\n")], &[], "analyzer-queries-worker.php")
            .expect("the analysis completes");

    assert_eq!(observation.issues, Vec::<String>::new());
    let mut audit = observation.audit;
    audit.sort();
    assert_eq!(
        audit,
        [
            r#"file {"expressions":["Sharp\\Map","App\\Shelf"],"returns":[]}"#,
            r#"{"App\\Shelf::counts":{"return":"Sharp\\Map","parameters":["Sharp\\Set"],"found":["Sharp\\Map"]},"Lib\\Sink::take":{"return":"int","parameters":["array"],"found":["int"]},"property":"Sharp\\Map","missing":[false,true,false],"descendants":["Child::run","Child::stop"],"nothing":[],"sink":[true,true,true,true,true]}"#
        ]
    );
}

const CONSTRUCTED_SOURCE: &str = "<?php

declare(strict_types=1);

function echo_type(mixed $value): string {}

function make_service(): mixed {}

function make_count(): mixed {}

function make_text(): mixed {}

function make_texts(): mixed {}

function make_iterable(): mixed {}

function make_same(mixed $value): mixed {}

function probe(): void
{
    echo_type(make_service());
    echo_type(make_count());
    echo_type(make_text());
    echo_type(make_texts());
    echo_type(make_iterable());
    echo_type(make_same('hello'));
}
";

#[test]
fn an_external_analyzer_reads_each_type_a_worker_returns_as_the_worker_means_it() {
    let observation = run_files(&[("src/Probe.php", CONSTRUCTED_SOURCE)], &[], "analyzer-echo-worker.php")
        .expect("the analysis completes");

    assert_eq!(
        observation.audit,
        [
            "Demo\\Service",
            "non-negative-int",
            "non-empty-string",
            "list<non-empty-string>",
            "iterable<mixed, scalar>",
            "string('hello')"
        ]
    );
}

#[test]
fn a_default_plugin_is_initialized_and_runs_once_disabled_defaults_are_re_enabled_by_the_alias_of_the_plugin() {
    let files = [("src/Probe.php", CONSTRUCTED_SOURCE)];
    let run = |enabled: &[&str], disable_defaults| {
        let enabled = enabled.iter().map(|alias| (*alias).to_owned()).collect::<Vec<_>>();

        let audit = run_files_with_plugins(
            &files,
            &["MAGO_ECHO_LOG_INITIALIZATION"],
            "analyzer-echo-worker.php",
            &enabled,
            disable_defaults,
            None,
        )
        .expect("the analysis completes")
        .audit;
        let initialized = audit.iter().any(|line| line == "initialized");

        (
            initialized,
            audit.len() - usize::from(initialized) * audit.iter().filter(|line| *line == "initialized").count(),
        )
    };

    assert_eq!(run(&[], true), (false, 0));
    assert_eq!(run(&["EXAMPLE"], true), (true, 6));
    assert_eq!(run(&[], false), (true, 6));
}

const MODEL: (&str, &str) = (
    "src/Lib/Model.php",
    "<?php\n\nnamespace Lib;\n\nclass Model\n{\n    public function find(): void\n    {\n    }\n\n    public function getName(): void\n    {\n    }\n}\n",
);

const POST: (&str, &str) = (
    "src/App/Post.sharp",
    "namespace App;\n\nimport Lib.Model;\n\nextern Model uses none;\n\npublic class Post : Model\n{\n    public Map<string, int> stock { get; set; } = [:];\n\n    public void run()\n    {\n        this.find();\n        this.getName();\n        let map = this.stock;\n    }\n}\n",
);

#[test]
fn a_provider_of_a_plain_class_serves_a_php_sharp_subclass_by_the_exact_method_name_and_by_its_prefix() {
    let observation = run_files(&[MODEL, POST, ("src/Probe.php", "<?php\n")], &[], "analyzer-echo-worker.php")
        .expect("the analysis completes");

    assert_eq!(observation.issues, Vec::<String>::new());
    assert_eq!(
        observation.audit,
        ["method Lib\\Model::find", "method Lib\\Model::getname", "property App\\Post App\\Post"]
    );
}

#[test]
fn the_reads_of_a_response_cut_short_or_naming_a_file_mago_did_not_analyze_are_refused() {
    let analyze = |corruption: Option<common::Corruption>| {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let audit = temporary.path().join("analyzed.txt");
        let registry = reads_registry_corrupted(&audit, &[], corruption);
        let mut service = IncrementalAnalysisService::new(
            owners_database(&[("src/A.php", owners_source("A", &[("run", true)]))]).read_only(),
            Default::default,
            Settings::new(PHPVersion::PHP85),
            ParserSettings::default(),
            Arc::new(registry),
        );

        service.analyze().map(|_| ()).map_err(|error| error.to_string())
    };

    assert_eq!(analyze(None), Ok(()));
    assert!(analyze(Some(reads_short)).is_err());
    assert!(analyze(Some(reads_unknown)).is_err());
}

fn reads_short(mut response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) == Some(0x8009) {
        response.pop();
    }

    Ok(response)
}

fn reads_unknown(response: Vec<Value>, _: &mut dyn WorkerRequestHandler) -> Result<Vec<Value>, WorkerError> {
    if kind(&response) != Some(0x8009) {
        return Ok(response);
    }

    Ok(response
        .into_iter()
        .map(
            |value| {
                if value == Value::String(b"src/A.php".to_vec()) { Value::String(b"src/b.php".to_vec()) } else { value }
            },
        )
        .collect())
}

#[test]
fn an_edit_of_a_class_a_worker_compared_a_type_of_analyzes_its_file_again() {
    let temporary = tempfile::tempdir().expect("temporary directory");
    let audit = temporary.path().join("analyzed.txt");
    let registry = reads_registry(&audit, &["MAGO_READS_COMPARE"]);
    let sources = |order: &[(&str, bool)]| {
        [
            ("src/Probe.php", "<?php\n".to_owned()),
            ("src/Order.php", owners_source("Order", order)),
            ("src/Unrelated.php", owners_source("Unrelated", &[("run", false)])),
        ]
    };
    let mut service = IncrementalAnalysisService::new(
        owners_database(&sources(&[("total", false)])).read_only(),
        Default::default,
        Settings::new(PHPVersion::PHP85),
        ParserSettings::default(),
        Arc::new(registry),
    );
    service.analyze().expect("the first analysis completes");
    let analyzed = || {
        let log = std::fs::read_to_string(&audit).expect("the audit log");
        std::fs::write(&audit, []).expect("the audit log clears");

        log.lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let first = analyzed();
    assert!(first.contains(&"compare [true,[true,true,false],false]".to_owned()), "{first:?}");

    service.update_database(owners_database(&sources(&[("total", false), ("subtotal", false)])).read_only());
    service.analyze_incremental(Some(&[FileId::new(b"src/Order.php")])).expect("the second analysis completes");
    let second = analyzed();
    assert!(second.contains(&"src/Probe.php".to_owned()), "an edit of `Order`, which a comparison named: {second:?}");

    let unrelated = |methods: &[(&str, bool)]| {
        let mut files = sources(&[("total", false), ("subtotal", false)]);
        files[2] = ("src/Unrelated.php", owners_source("Unrelated", methods));
        owners_database(&files).read_only()
    };
    service.update_database(unrelated(&[("run", false), ("stop", false)]));
    service.analyze_incremental(Some(&[FileId::new(b"src/Unrelated.php")])).expect("the third analysis completes");
    let third = analyzed();
    assert!(!third.contains(&"src/Probe.php".to_owned()), "an edit of a class no comparison named: {third:?}");
}

#[test]
fn an_external_analyzer_is_not_sent_a_type_nested_past_the_maximum_depth() {
    let nesting = "$v = [$v];\n    ".repeat(300);
    let source = format!(
        "<?php\n\ndeclare(strict_types=1);\n\nfunction echo_type(mixed $value): string {{}}\n\nfunction deep(): void\n{{\n    $v = 1;\n    {nesting}echo_type($v);\n}}\n"
    );

    assert_eq!(
        run_files(&[("src/Probe.php", &source)], &[], "analyzer-echo-worker.php").map(|o| o.audit),
        Ok(Vec::new())
    );
}

const ORDER_SOURCE: (&str, &str) = ("src/Demo/Order.sharp", "namespace Demo;\n\npublic class Order {}\n");

const CLASS_VALUE_SOURCE: (&str, &str) = (
    "src/Demo/Probe.sharp",
    "namespace Demo;\n\nimport Tools;\n\nextern Tools.echo_type uses none;\n\npublic class Probe\n{\n    public static string run(Class<Order> one, Class<int | string> several)\n    {\n        Tools.echo_type(one);\n        Tools.echo_type(several);\n\n        return \"\";\n    }\n}\n",
);

#[test]
fn an_external_analyzer_receives_a_class_value_of_one_type_as_that_class_and_of_several_as_a_class_string() {
    let observation = run_files(
        &[ECHO_FUNCTION, ECHO_NAMESPACE, ECHO_EXTERNS, ORDER_SOURCE, CLASS_VALUE_SOURCE],
        &[],
        "analyzer-echo-worker.php",
    )
    .expect("the analysis completes");

    assert_eq!(
        observation.audit,
        ["class-string<Demo\\Order>", "class-string<int|string>"],
        "{:?}",
        observation.issues
    );
}

fn nested_probe(kind: &str, levels: usize) -> String {
    let (open, close) = match kind {
        "list" => ("List<".repeat(levels), ">".repeat(levels)),
        "set" => ("Set<".repeat(levels), ">".repeat(levels)),
        "key" => ("Map<".repeat(levels), ", int>".repeat(levels)),
        _ => ("Map<int, ".repeat(levels), ">".repeat(levels)),
    };
    let ty = match kind {
        "key" | "value" => format!("{open}int{close}"),
        _ => format!("{open}int{close}"),
    };

    format!(
        "namespace Demo;\n\nimport Tools;\n\nextern Tools.echo_type uses none;\n\npublic class Probe\n{{\n    public static string run({ty} nested)\n    {{\n        Tools.echo_type(nested);\n\n        return \"\";\n    }}\n}}\n"
    )
}

#[test]
fn an_external_analyzer_is_not_sent_a_list_a_map_key_a_map_value_or_a_set_element_nested_past_the_maximum_depth() {
    let audit = |kind: &str, levels: usize| {
        let source = nested_probe(kind, levels);
        let observation = run_files(
            &[ECHO_FUNCTION, ECHO_NAMESPACE, ECHO_EXTERNS, ("src/Demo/Probe.sharp", &source)],
            &[],
            "analyzer-echo-worker.php",
        )
        .expect("the analysis completes");

        (observation.audit.len(), observation.issues)
    };

    let mut deepest = Vec::new();
    for kind in ["list", "set", "key", "value"] {
        assert_eq!(audit(kind, 3).0, 1, "{kind} nested 3 levels: {:?}", audit(kind, 3).1);
        assert_eq!(audit(kind, 86).0, 0, "{kind} nested 86 levels");
        let (mut sent, mut refused) = (3, 86);
        while refused - sent > 1 {
            let middle = (sent + refused) / 2;
            if audit(kind, middle).0 == 1 {
                sent = middle;
            } else {
                refused = middle;
            }
        }
        deepest.push(sent);
    }

    assert_eq!(deepest, [84, 84, 63, 84], "deepest levels sent for list, set, key, value");
}

#[test]
fn a_property_or_forwarded_call_provider_receives_a_php_sharp_receiver_with_its_maps_and_a_php_receiver_with_its_arrays()
 {
    let library = (
        "src/Lib/Shelf.php",
        "<?php\n\nnamespace Lib;\n\n/** @template T */\nclass Shelf\n{\n    /** @var T */\n    public mixed $stock;\n}\n\n/** @template T */\nclass Magic\n{\n    public function __get(string $name): mixed\n    {\n        return null;\n    }\n}\n",
    );
    let sharp = (
        "src/App/Report.sharp",
        "namespace App;\n\nimport Lib.Shelf;\nimport Lib.Magic;\n\nextern Shelf uses none;\nextern Magic uses none;\n\npublic class Report\n{\n    public static void run(Shelf<Map<string, int>> shelf, Magic<Map<string, int>> magic)\n    {\n        var stock = shelf.stock;\n        var other = magic.anything;\n    }\n}\n",
    );
    let php = (
        "src/Report.php",
        "<?php\n\ndeclare(strict_types=1);\n\nuse Lib\\Magic;\nuse Lib\\Shelf;\n\n/**\n * @param Shelf<array<string, int>> $shelf\n * @param Magic<array<string, int>> $magic\n */\nfunction report(Shelf $shelf, Magic $magic): void\n{\n    $stock = $shelf->stock;\n    $other = $magic->anything;\n}\n",
    );
    let observation = run_files(&[library, sharp, php], &[], "analyzer-echo-worker.php").expect("completes");

    let mut audit = observation.audit;
    audit.sort();

    assert_eq!(
        audit,
        [
            "forward Lib\\Magic property anything Lib\\Magic<Sharp\\Map>",
            "forward Lib\\Magic property anything Lib\\Magic<array>",
            "property Lib\\Shelf Lib\\Shelf<Sharp\\Map>",
            "property Lib\\Shelf Lib\\Shelf<array>",
        ],
        "{:?}",
        observation.issues
    );
}

const REQUEST_TYPES_SOURCE: &str = "<?php

declare(strict_types=1);

namespace Lib {
    final class Model
    {
        public function pick(int $value, \\Closure $taker): void {}
    }
}

namespace {
    function assert_as(mixed $value, mixed $model): void {}

    function echo_type(mixed $value): string
    {
        return '';
    }

    function probe(Lib\\Model $model, mixed $value): void
    {
        $model->pick(1, static fn(): int => 1);
        assert_as($value, 'hello');
        echo_type($value);
    }
}
";

#[test]
fn a_worker_answers_a_signature_and_an_assertion_with_the_types_of_its_request() {
    let observation = run_files(&[("src/Probe.php", REQUEST_TYPES_SOURCE)], &[], "analyzer-echo-worker.php")
        .expect("the analysis completes");

    assert_eq!(observation.audit, ["method Lib\\Model::pick", "string('hello')"], "{:?}", observation.issues);
    assert_eq!(observation.issues.len(), 1, "{:?}", observation.issues);
    assert!(
        observation.issues[0].contains("`Lib\\Model::pick`: expected `Lib\\Model`, but found"),
        "{:?}",
        observation.issues
    );
}

const SETUP_SOURCE: (&str, &str) = (
    "src/Lib/Setup.php",
    "<?php\n\ndeclare(strict_types=1);\n\nnamespace Lib;\n\nclass Setup\n{\n    protected int $first;\n\n    protected int $second;\n\n    public function setUp(): void\n    {\n        $this->first = 1;\n    }\n\n    public function initialize(): void\n    {\n        $this->second = 2;\n    }\n}\n",
);

#[test]
fn a_worker_naming_the_same_class_initializer_in_two_cases_initializes_it_once() {
    let issues = |switches: &[&str]| {
        run_files(&[SETUP_SOURCE], switches, "analyzer-echo-worker.php").expect("the analysis completes").issues
    };

    assert_eq!(issues(&[]), Vec::<String>::new());
    assert!(!issues(&["MAGO_ECHO_NO_INITIALIZERS"]).is_empty());
}

const CRATE: (&str, &str) = (
    "src/App/Crate.sharp",
    "namespace App;\n\nimport Vendor.Pdf;\n\n[Badge(Pdf.DEFAULT_DPI)]\npublic class Crate {}\n",
);
const BADGE: (&str, &str) = (
    "src/App/Badge.php",
    "<?php\n\nnamespace App;\n\n#[\\Attribute]\nfinal class Badge\n{\n    public function __construct(public int $dpi) {}\n}\n",
);
const PDF: (&str, &str) = ("src/Vendor/pdf.php", "<?php\n\nnamespace Vendor\\Pdf;\n\nconst DEFAULT_DPI = 300;\n");
const CALLER: (&str, &str) = (
    "src/Lib/Caller.php",
    "<?php\n\nnamespace Lib;\n\nfinal class Caller\n{\n    public function run(): int\n    {\n        return Sink::take([]);\n    }\n}\n",
);

#[test]
fn a_worker_reads_an_attribute_and_the_references_of_a_php_sharp_class_as_its_file_keys_them() {
    let observation = run_files(
        &[CRATE, BADGE, PDF, SHELF, SINK, CALLER, ("src/Probe.php", "<?php\n")],
        &["MAGO_QUERIES_EXTRA", "MAGO_QUERIES_REFERENCES"],
        "analyzer-queries-worker.php",
    )
    .expect("the analysis completes");
    let mut audit = observation.audit;
    audit.sort();

    assert_eq!(
        audit,
        [
            r#"file {"expressions":["Sharp\\Map","App\\Shelf"],"returns":[]}"#,
            r#"references {"from sharp":2,"from sharp in another case":0,"from plain in another case":2,"to plain in another case":1,"to sharp":2}"#,
            r#"{"attribute":"Vendor\\Pdf\\DEFAULT_DPI"}"#,
        ],
        "{:?}",
        observation.issues
    );
}

const NESTED_CLASSES: [(&str, &str); 5] = [
    ("Taxable", "src/Taxable.php"),
    ("Invoice", "src/Invoice.php"),
    ("Shipment", "src/Shipment.php"),
    ("Status", "src/Status.php"),
    ("Customer", "src/Customer.php"),
];

#[test]
fn an_edit_of_a_class_a_worker_compared_only_inside_an_intersection_a_class_string_an_enum_or_an_object_shape_analyzes_its_file_again()
 {
    for (edited, _) in NESTED_CLASSES {
        let temporary = tempfile::tempdir().expect("temporary directory");
        let audit = temporary.path().join("analyzed.txt");
        let registry = reads_registry(&audit, &["MAGO_READS_COMPARE"]);
        let sources = |edited_methods: &[(&str, bool)]| {
            let mut files = vec![("src/Probe.php", "<?php\n".to_owned())];
            for (class, file) in NESTED_CLASSES {
                let methods: &[(&str, bool)] = if class == edited { edited_methods } else { &[("run", false)] };
                files.push((file, owners_source(class, methods)));
            }

            files
        };
        let mut service = IncrementalAnalysisService::new(
            owners_database(&sources(&[("run", false)])).read_only(),
            Default::default,
            Settings::new(PHPVersion::PHP85),
            ParserSettings::default(),
            Arc::new(registry),
        );
        service.analyze().expect("the first analysis completes");
        std::fs::write(&audit, []).expect("the audit log clears");

        service.update_database(owners_database(&sources(&[("run", false), ("stop", false)])).read_only());
        let file = NESTED_CLASSES.iter().find(|(class, _)| *class == edited).expect("a class of the list").1;
        service.analyze_incremental(Some(&[FileId::new(file.as_bytes())])).expect("the second analysis completes");
        let second = std::fs::read_to_string(&audit).expect("the audit log");

        assert!(second.lines().any(|line| line == "src/Probe.php"), "an edit of `{edited}`: {second:?}");
    }
}

#[test]
fn a_call_checked_again_in_a_loop_sends_each_argument_as_php_gets_it_on_every_check() {
    let probe = (
        "src/Probe.sharp",
        "namespace Demo;\n\nimport Tools;\n\nextern Tools.echo_type uses none;\n\npublic class Probe\n{\n    public static string run(Map<string, int> map)\n    {\n        int count = 0;\n\n        while (count < 3)\n        {\n            Tools.echo_type(map);\n            count = count + 1;\n        }\n\n        return \"\";\n    }\n}\n",
    );
    let observation = run_files(&[ECHO_FUNCTION, ECHO_NAMESPACE, ECHO_EXTERNS, probe], &[], "analyzer-echo-worker.php")
        .expect("the analysis completes");

    assert!(!observation.audit.is_empty(), "{:?}", observation.issues);
    assert!(observation.audit.iter().all(|line| line == "array<string, int>"), "{:?}", observation.audit);
}
