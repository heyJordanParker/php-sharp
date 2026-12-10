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
use mago_database::file::FileType;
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
    assert!(!analyze(RETURN_TYPE_SOURCE, &["MAGO_INVOCATION_WIRE_FOREIGN_PROTOCOL"]).is_empty());
}

#[test]
fn a_type_comparison_batch_of_no_comparisons_is_refused() {
    assert!(!analyze(RETURN_TYPE_SOURCE, &["MAGO_INVOCATION_WIRE_EMPTY_COMPARISON"]).is_empty());
}

#[test]
fn a_signature_naming_a_parameter_with_no_variable_name_is_refused() {
    assert!(!analyze(SIGNATURE_SOURCE, &["MAGO_INVOCATION_WIRE_SIGNATURE_NAME"]).is_empty());
}

#[test]
fn an_assertion_answer_that_asserts_nothing_is_refused() {
    assert!(!analyze(ASSERTION_SOURCE, &["MAGO_INVOCATION_WIRE_EMPTY_ASSERTION"]).is_empty());
}

#[test]
fn a_class_initializer_that_is_no_method_name_is_refused() {
    let accepted = analyze(INITIALIZER_SOURCE, &[]);
    let refused = analyze(INITIALIZER_SOURCE, &["MAGO_INVOCATION_WIRE_INITIALIZER_NAME"]);

    assert_ne!(accepted, refused);
}

#[test]
fn an_issue_filter_removing_one_issue_twice_fails_the_analysis() {
    let mut switches = FILTER_SWITCHES.to_vec();
    switches.push("MAGO_INVOCATION_WIRE_FILTER_ORDER");

    let error = try_analyze(FILTER_SOURCE, &switches).expect_err("the analysis fails");
    assert!(error.contains("strictly increasing"), "{error}");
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

struct Observation {
    issues: Vec<String>,
    audit: Vec<String>,
}

fn run_files(files: &[(&'static str, &str)], switches: &[&str], worker: &str) -> Result<Observation, String> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let temporary = tempfile::tempdir().expect("temporary directory");
    let audit = temporary.path().join("invocations.txt");
    std::fs::write(&audit, []).expect("audit file");
    let mut environment = vec![("MAGO_INVOCATION_AUDIT_LOG", audit.to_str().expect("a UTF-8 path"))];
    environment.extend(switches.iter().map(|switch| (*switch, "1")));
    let host = common::host(
        &repository.join("composer/tests/Sdk/Fixtures").join(worker),
        common::NO_DEADLINE,
        common::NO_DEADLINE,
        &environment,
    );
    let external = ExternalAnalyzer::initialize([host], PHPVersion::PHP85, &[], false).expect("the worker registers");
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
        source.push_str(&format!("\n/** @param {ty} $v */\nfunction probe_{index}(mixed $v): void\n{{\n    expect(echo_type($v));\n}}\n"));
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
