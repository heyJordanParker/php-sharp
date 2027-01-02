#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_hash::HashSet;
use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::reach::ReferenceGraph;
use mago_analyzer::reach::walk_tests;
use mago_analyzer::settings::Settings;
use mago_codex::symbol::SymbolIdentifier;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::membership::CanonicalFolders;
use mago_objects::Objects;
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

fn empty_database() -> Database<'static> {
    Database::new(DatabaseConfiguration {
        workspace: Cow::Owned(Path::new("/test").to_path_buf()),
        paths: vec![Cow::Borrowed(b"src")],
        includes: vec![],
        patches: vec![],
        excludes: vec![],
        extensions: vec![Cow::Borrowed(b"sharp")],
        glob: mago_database::GlobSettings::default(),
    })
}

fn service_over(database: &Database<'_>) -> IncrementalAnalysisService {
    IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        Settings::default(),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    )
}

/// The standard library's attribute, which these files are analyzed without.
const TEST_ATTRIBUTE: &str = "namespace Sharp.Testing;\n\n[\\Attribute]\npublic class Test {}\n";

fn analyzed(code: &str, bindings: &str) -> IncrementalAnalysisService {
    let mut database = empty_database();
    let code = format!("namespace App;\n\n{code}");
    database.add(File::new(Cow::Borrowed(b"src/App.sharp"), FileType::Host, None, Cow::Owned(code.into_bytes())));
    let name = Cow::Borrowed(&b"src/Test.sharp"[..]);
    database.add(File::new(name, FileType::Host, None, Cow::Borrowed(TEST_ATTRIBUTE.as_bytes())));
    // A plain PHP class, which only an `extern` line says anything about.
    let mailer = "<?php\n\nclass Mailer\n{\n    public function send(): void {}\n}\n";
    let name = Cow::Borrowed(&b"src/Mailer.php"[..]);
    database.add(File::new(name, FileType::Host, None, Cow::Borrowed(mailer.as_bytes())));
    if !bindings.is_empty() {
        let module = format!("namespace App;\n\nmodule\n{{\n{bindings}\n}}\n");
        let name = Cow::Borrowed(&b"src/Module.sharp"[..]);
        database.add(File::new(name, FileType::Host, None, Cow::Owned(module.into_bytes())));
    }
    let mut service = service_over(&database);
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

/// Small random numbers, the same in each run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, count: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);

        (self.0 >> 33) % count
    }
}

const CLASSES: u64 = 12;
const TEST_CLASSES: u64 = 10;

/// A body that runs what a few of the project's classes do, each in one of the ways a test reaches code.
fn random_body(numbers: &mut Numbers) -> String {
    let calls: Vec<String> = (0..numbers.below(3))
        .map(|_| {
            let (class, method) = (numbers.below(CLASSES), numbers.below(3));
            match numbers.below(6) {
                0 => format!("new C{class}().shared()"),
                1 => format!("Ways.deliver(new C{class}())"),
                2 => "Ways.pay(new Paid())".to_owned(),
                3 => format!("C{class}.LIMIT"),
                4 => format!("Ways.map(x => x + new C{class}().m{method}())"),
                _ => format!("new C{class}().m{method}()"),
            }
        })
        .collect();

    std::iter::once(numbers.below(100).to_string()).chain(calls).collect::<Vec<_>>().join(" + ")
}

/// The file of the class `C<place>` or, past [`CLASSES`], of a test class.
fn random_file(place: u64, numbers: &mut Numbers) -> (String, String) {
    let bodies: Vec<String> = (0..4).map(|_| random_body(numbers)).collect();
    if place < CLASSES {
        let base = if place % 3 == 1 { format!("C{}, Sender", place - 1) } else { "Sender".to_owned() };
        let shared = if place % 3 == 1 { "" } else { "    public int shared() => 3;\n" };
        let listens = if place == 5 { "    public void record(Paid paid) on Paid { this.m0(); }\n" } else { "" };
        let over = if place % 3 == 1 { "override" } else { "virtual" };
        let code = format!(
            "namespace App;\n\npublic class C{place} : {base}\n{{\n    public const int LIMIT = {place};\n{shared}{listens}    public {over} int send() => {};\n    public {over} int m0() => {};\n    public {over} int m1() => {};\n    public {over} int m2() => {};\n}}\n",
            bodies[0], bodies[1], bodies[2], bodies[3],
        );

        return (format!("src/C{place}.sharp"), code);
    }
    let code = format!(
        "namespace App;\n\nimport Sharp.Testing.Test;\n\npublic class T{place}\n{{\n    private int start = {};\n\n    [Test]\n    public int first() => {};\n\n    [Test]\n    public int second() {{ const made = {}; return made + {}; }}\n}}\n",
        place, bodies[1], bodies[2], bodies[3],
    );

    (format!("src/T{place}.sharp"), code)
}

#[test]
fn a_walk_after_edits_of_bodies_finds_what_a_walk_of_every_test_finds() {
    let mut numbers = Numbers(7);
    let mut database = empty_database();
    let mut add = |name: String, code: String| {
        database.add(File::new(Cow::Owned(name.into_bytes()), FileType::Host, None, Cow::Owned(code.into_bytes())))
    };
    add("src/Test.sharp".to_owned(), TEST_ATTRIBUTE.to_owned());
    add(
        "src/Shared.sharp".to_owned(),
        "namespace App;\n\npublic interface Sender\n{\n    int send();\n}\n\npublic class Paid {}\n\npublic class Ways\n{\n    public static int deliver(Sender sender) => sender.send();\n    public static int pay(Paid paid) => 1;\n    public static int map(Function<int(int)> step) => step(1);\n}\n".to_owned(),
    );
    let files: Vec<FileId> = (0..CLASSES + TEST_CLASSES)
        .map(|place| {
            let (name, code) = random_file(place, &mut numbers);

            add(name, code)
        })
        .collect();
    let mut service = service_over(&database);
    service.analyze().expect("the files analyze");
    assert_eq!(service.walked_tests().tests.len(), 2 * TEST_CLASSES as usize);

    let folder = tempfile::tempdir().unwrap();
    let objects = Objects::at(folder.path());
    for round in 0..20 {
        // Another run goes on from what this one stored, with its walk or with an earlier one.
        let stored = (round % 3 != 0).then(|| service.persist(b"key", 0, &objects).expect("the analysis is stored"));
        for _ in 0..=numbers.below(2) {
            let place = numbers.below(CLASSES + TEST_CLASSES);
            let (_, code) = random_file(place, &mut numbers);
            database.update(files[place as usize], Cow::Owned(code.into_bytes()));
        }
        match stored {
            Some(root) => {
                service = service_over(&database);
                let folders = CanonicalFolders::default();
                assert!(service.restore(&objects, root, b"key", None, &folders).expect("the analysis is restored"));
            }
            None => service.update_database(database.read_only()),
        }
        service.analyze_incremental(None).expect("the files analyze again");
        if round % 5 == 0 {
            continue;
        }

        let walked = service.walked_tests().clone();
        assert_eq!(walked.tests, walk_tests(service.codebase(), service.symbol_references()).tests);
    }
}
