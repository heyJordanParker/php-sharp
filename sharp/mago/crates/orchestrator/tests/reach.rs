#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::reach::Reach;
use mago_analyzer::reach::ReferenceGraph;
use mago_analyzer::settings::Settings;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_syntax::settings::ParserSettings;
use mago_word::word;

/// What the test `App\Tests::run` reaches in the PHP# file `code` of the namespace `App`, with the bindings
/// `bindings` in its base module.
fn reached(code: &str, bindings: &str) -> Reach {
    walked(code, bindings).0
}

/// What [`reached`] gives, with the hash of it.
fn walked(code: &str, bindings: &str) -> (Reach, u64) {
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

    let graph = ReferenceGraph::new(service.codebase(), service.symbol_references());
    let reach = graph.reach(word("App\\Tests"), word("run"));
    let fingerprint = graph.fingerprint(&reach);

    (reach, fingerprint)
}

fn reaches(reach: &Reach, class: &str, method: &str) -> bool {
    reach.symbols.contains(&(word(class), word(method)))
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
