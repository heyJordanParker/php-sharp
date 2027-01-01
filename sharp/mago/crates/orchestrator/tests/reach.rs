#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_hash::HashSet;
use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::reach::ReferenceGraph;
use mago_analyzer::reach::packages_on_the_server;
use mago_analyzer::reach::walk_tests;
use mago_analyzer::settings::Settings;
use mago_codex::symbol::SymbolIdentifier;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_syntax::settings::ParserSettings;
use mago_word::word;

/// What the test `App\Tests::run` reaches in the PHP# file `code` of the namespace `App`, with the bindings
/// `bindings` in its base module.
fn reached(code: &str, bindings: &str) -> HashSet<SymbolIdentifier> {
    walked(code, bindings).0
}

/// What [`reached`] gives, with the hash of it.
fn walked(code: &str, bindings: &str) -> (HashSet<SymbolIdentifier>, u64) {
    let service = analyzed(code, bindings);
    let graph = ReferenceGraph::new(service.codebase(), service.symbol_references());
    let reach = graph.reach(word("App\\Tests"), word("run"));
    let fingerprint = graph.fingerprint(&reach);

    (graph.symbols(&reach).collect(), fingerprint)
}

fn analyzed(code: &str, bindings: &str) -> IncrementalAnalysisService {
    let mut database = Database::new(DatabaseConfiguration {
        workspace: Cow::Owned(Path::new("/test").to_path_buf()),
        paths: vec![Cow::Borrowed(b"src")],
        includes: vec![],
        patches: vec![],
        excludes: vec![],
        extensions: vec![Cow::Borrowed(b"sharp")],
        glob: mago_database::GlobSettings::default(),
    });
    let code = format!("namespace App;\n\n{code}");
    database.add(File::new(Cow::Borrowed(b"src/App.sharp"), FileType::Host, None, Cow::Owned(code.into_bytes())));
    // The standard library's attribute, which these files are analyzed without.
    let attribute = "namespace Sharp.Testing;\n\n[\\Attribute]\npublic class Test {}\n";
    let name = Cow::Borrowed(&b"src/Test.sharp"[..]);
    database.add(File::new(name, FileType::Host, None, Cow::Borrowed(attribute.as_bytes())));
    // A plain PHP class, which only an `extern` line says anything about.
    let mailer = "<?php\n\nclass Mailer\n{\n    public function send(): void {}\n}\n";
    let name = Cow::Borrowed(&b"src/Mailer.php"[..]);
    database.add(File::new(name, FileType::Host, None, Cow::Borrowed(mailer.as_bytes())));
    if !bindings.is_empty() {
        let module = format!("namespace App;\n\nmodule\n{{\n{bindings}\n}}\n");
        let name = Cow::Borrowed(&b"src/Module.sharp"[..]);
        database.add(File::new(name, FileType::Host, None, Cow::Owned(module.into_bytes())));
    }
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        Settings::default(),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    );
    service.analyze().expect("the files analyze");

    service
}

fn reaches(reach: &HashSet<SymbolIdentifier>, class: &str, method: &str) -> bool {
    reach.contains(&(word(class), word(method)))
}

const SENDERS: &str = "public interface Sender\n{\n    int send();\n}\n\npublic class FakeSender : Sender\n{\n    public int send() => 1;\n}\n\npublic class RealSender : Sender\n{\n    public int send() => 2;\n}\n\n";

#[test]
fn a_method_reaches_what_it_calls_and_not_its_class_s_other_methods() {
    let reach = reached(
        "public class Price\n{\n    public int withTax() => this.tax();\n    private int tax() => 2;\n    public int net() => 1;\n}\n\npublic class Tests\n{\n    public int run() => new Price().withTax();\n}\n",
        "",
    );

    assert!(reaches(&reach, "App\\Price", "withTax"));
    assert!(reaches(&reach, "App\\Price", "tax"));
    assert!(!reaches(&reach, "App\\Price", "net"));
}

#[test]
fn a_call_through_an_interface_reaches_only_the_classes_reached_code_creates() {
    let reach = reached(
        &format!(
            "{SENDERS}public class Order\n{{\n    public Order(private Sender sender) {{}}\n    public int place() => this.sender.send();\n}}\n\npublic class Tests\n{{\n    public int run() => new Order(new FakeSender()).place();\n}}\n"
        ),
        "    singleton Sender = RealSender;",
    );

    assert!(reaches(&reach, "App\\FakeSender", "send"));
    assert!(!reaches(&reach, "App\\RealSender", "send"));
}

#[test]
fn a_class_created_after_the_call_still_runs_its_method() {
    let reach = reached(
        "public interface Sender\n{\n    int send();\n}\n\npublic class Late : Sender\n{\n    public int send() => 1;\n}\n\npublic class Tests\n{\n    public int run() => this.deliver(this.make());\n    private int deliver(Sender sender) => sender.send();\n    private Sender make() => new Late();\n}\n",
        "",
    );

    assert!(reaches(&reach, "App\\Late", "send"));
}

#[test]
fn a_service_the_test_class_takes_reaches_the_class_its_module_binds() {
    let tests = "public class Tests\n{\n    public Tests(private Sender sender) {}\n    public int run() => this.sender.send();\n}\n";
    let class = reached(&format!("{SENDERS}{tests}"), "    singleton Sender = RealSender;");
    let expression = reached(&format!("{SENDERS}{tests}"), "    singleton Sender = new RealSender();");

    assert!(reaches(&class, "App\\RealSender", "send"));
    assert!(!reaches(&class, "App\\FakeSender", "send"));
    assert!(reaches(&expression, "App\\RealSender", "send"));
    assert!(!reaches(&expression, "App\\FakeSender", "send"));
}

#[test]
fn an_event_that_can_be_created_reaches_its_listeners() {
    let reach = reached(
        "public class Paid {}\n\npublic class Log\n{\n    public void record(Paid paid) on Paid {}\n}\n\npublic class Tests\n{\n    public void run() { const paid = new Paid(); }\n}\n",
        "",
    );

    assert!(reaches(&reach, "App\\Log", "record"));
}

#[test]
fn a_program_the_test_names_is_built_and_runs_its_main() {
    let reach = reached(
        &format!(
            "{SENDERS}public class Web\n{{\n    public Web(private Sender sender) {{}}\n    public void main() {{ this.sender.send(); }}\n}}\n\npublic class Tests\n{{\n    public void run() {{ const front = typeof(Web); }}\n}}\n"
        ),
        "    singleton Sender = RealSender;",
    );

    assert!(reaches(&reach, "App\\Web", "main"));
    assert!(reaches(&reach, "App\\RealSender", "send"));
}

#[test]
fn the_hash_changes_only_with_what_the_test_reaches() {
    let hash = |price: &str, net: &str, bindings: &str| {
        let code = format!(
            "{SENDERS}public class Price\n{{\n    public int withTax() => {price};\n    public int net() => {net};\n}}\n\npublic class Tests\n{{\n    public Tests(private Sender sender) {{}}\n    public int run() => new Price().withTax() + this.sender.send();\n}}\n"
        );

        walked(&code, bindings).1
    };
    let real = "    singleton Sender = RealSender;";
    let first = hash("2", "1", real);

    assert_eq!(first, hash("2", "1", real));
    assert_eq!(first, hash("2", "7", real), "`net` is not reached");
    assert_ne!(first, hash("3", "1", real), "`withTax` is reached");
    assert_ne!(first, hash("2", "1", "    singleton Sender = FakeSender;"), "the binding is reached");
}

#[test]
fn each_method_marked_test_has_its_own_hash() {
    let service = analyzed(
        "import Sharp.Testing.Test;\n\npublic class Price\n{\n    public int withTax() => 2;\n}\n\npublic class PriceTests\n{\n    [Test]\n    public void adds() { new Price().withTax(); }\n\n    [Test]\n    public void waits() {}\n\n    public void helps() {}\n}\n",
        "",
    );

    let tests = walk_tests(service.codebase(), service.symbol_references()).tests;

    let names: Vec<&str> = tests.iter().map(|test| test.name.as_str()).collect();
    assert_eq!(names, ["App\\PriceTests::adds", "App\\PriceTests::waits"]);
    assert!(tests.iter().all(|test| test.hash.is_some()));
    assert_ne!(tests[0].hash, tests[1].hash);
}

#[test]
fn a_test_that_runs_plain_php_declared_uses_any_has_no_hash() {
    let service = analyzed(
        "import Sharp.Testing.Test;\nimport Mailer;\n\nextern Mailer uses any;\n\npublic class MailerTests\n{\n    [Test]\n    public void sends() { new Mailer().send(); }\n}\n\npublic class QuietTests\n{\n    [Test]\n    public void waits() {}\n}\n",
        "",
    );

    let tests = walk_tests(service.codebase(), service.symbol_references()).tests;

    let hashed: Vec<bool> = tests.iter().map(|test| test.hash.is_some()).collect();
    assert_eq!(hashed, [false, true]);
}

/// What is said of a program whose `code` may call `Test`, where the file that declares it is a package's.
fn said_of_packages(code: &str) -> Vec<String> {
    let service = analyzed(code, "");
    let package = service.codebase().get_class_like(word("Sharp\\Testing\\Test")).map(|class| class.span.file_id);
    let issues = packages_on_the_server(service.codebase(), service.symbol_references(), |file| Some(file) == package);

    issues.into_iter().map(|issue| issue.message).collect()
}

#[test]
fn a_package_the_server_calls_is_named_with_its_caller() {
    let titles =
        "import Sharp.Testing.Test;\n\npublic class Titles\n{\n    public Object shown() => new Test();\n}\n\n";
    let program = |body: &str| {
        said_of_packages(&format!("{titles}public class Web\n{{\n    public void main() {{ {body} }}\n}}\n"))
    };

    assert_eq!(
        program("new Titles().shown();"),
        ["`Titles.shown` runs on the server, and `new Test` runs in the browser alone."]
    );
    assert!(program("new Titles();").is_empty(), "nothing the program runs calls it");
}

/// Whether the one test of `code` gets another hash when `from` becomes `to`.
fn hash_changes(code: &str, from: &str, to: &str) -> bool {
    assert!(code.contains(from), "the code holds `{from}`");
    let hash = |code: &str| {
        let service = analyzed(code, "");
        let tests = walk_tests(service.codebase(), service.symbol_references()).tests;
        assert_eq!(tests.len(), 1, "the code holds one test");

        tests[0].hash
    };

    hash(code) != hash(&code.replace(from, to))
}

#[test]
fn an_edit_to_anything_a_test_runs_gives_it_another_hash() {
    let code = "import Sharp.Testing.Test;\n\npublic class Base\n{\n    public int fee() => 7;\n}\n\npublic class Rates\n{\n    public const int RATE = 3;\n}\n\npublic enum Currency : string\n{\n    case euro = \"EUR\";\n}\n\npublic class Price : Base\n{\n    private int start = 100;\n    public int total() => this.one() + this.fee() + Rates.RATE + this.start;\n    private int one() => this.two();\n    private int two() => 4;\n    public Currency currency() => Currency.euro;\n}\n\npublic class PriceTests\n{\n    [Test]\n    public void adds() { const price = new Price(); price.total(); price.currency(); }\n}\n";
    let edits = [
        ("a method three calls away", "two() => 4", "two() => 5"),
        ("a method of the base class", "fee() => 7", "fee() => 8"),
        ("a constant", "RATE = 3", "RATE = 9"),
        ("an enum case", "\"EUR\"", "\"USD\""),
        ("a property's initial value", "start = 100", "start = 200"),
        ("the test's own body", "price.total(); ", "price.total(); price.total(); "),
    ];

    let kept: Vec<&str> =
        edits.iter().filter(|(_, from, to)| !hash_changes(code, from, to)).map(|(what, ..)| *what).collect();

    assert_eq!(kept, Vec::<&str>::new());
}

#[test]
fn a_program_a_test_constructs_takes_no_service_from_a_module() {
    let reach = reached(
        &format!(
            "{SENDERS}public class Commands\n{{\n    public Commands(private Sender sender) {{}}\n    public int main() => this.sender.send();\n}}\n\npublic class Tests\n{{\n    public int run() => new Commands(new FakeSender()).main();\n    public int real() => new RealSender().send();\n}}\n"
        ),
        "    singleton Sender = RealSender;",
    );

    assert!(reaches(&reach, "App\\Commands", "main"));
    assert!(reaches(&reach, "App\\FakeSender", "send"));
    assert!(!reaches(&reach, "App\\RealSender", "send"));
}
