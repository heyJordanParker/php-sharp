#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_codex::reach::Reach;
use mago_codex::reach::ReferenceGraph;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_syntax::settings::ParserSettings;
use mago_word::word;

/// What running `App\Tests::run` reaches in the one PHP# file `code` of the namespace `App`.
fn reached(code: &str) -> Reach {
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
    let mut service = IncrementalAnalysisService::new(
        database.read_only(),
        Default::default,
        Settings::default(),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    );
    service.analyze().expect("the file analyzes");

    ReferenceGraph::new(service.codebase(), service.symbol_references()).reach(&[(word("App\\Tests"), word("run"))])
}

fn reaches(reach: &Reach, class: &str, method: &str) -> bool {
    reach.symbols.contains(&(word(class), word(method)))
}

#[test]
fn a_method_reaches_what_it_calls_and_not_its_class_s_other_methods() {
    let reach = reached(
        "public class Price\n{\n    public int withTax() => this.tax();\n    private int tax() => 2;\n    public int net() => 1;\n}\n\npublic class Tests\n{\n    public int run() => new Price().withTax();\n}\n",
    );

    assert!(reaches(&reach, "App\\Price", "withTax"));
    assert!(reaches(&reach, "App\\Price", "tax"));
    assert!(!reaches(&reach, "App\\Price", "net"));
}

#[test]
fn a_call_through_an_interface_reaches_only_the_classes_reached_code_creates() {
    let reach = reached(
        "public interface Sender\n{\n    int send();\n}\n\npublic class FakeSender : Sender\n{\n    public int send() => 1;\n}\n\npublic class RealSender : Sender\n{\n    public int send() => 2;\n}\n\npublic class Order\n{\n    public Order(private Sender sender) {}\n    public int place() => this.sender.send();\n}\n\npublic class Tests\n{\n    public int run() => new Order(new FakeSender()).place();\n}\n",
    );

    assert!(reaches(&reach, "App\\FakeSender", "send"));
    assert!(!reaches(&reach, "App\\RealSender", "send"));
}

#[test]
fn a_class_created_after_the_call_still_runs_its_method() {
    let reach = reached(
        "public interface Sender\n{\n    int send();\n}\n\npublic class Late : Sender\n{\n    public int send() => 1;\n}\n\npublic class Tests\n{\n    public int run() => this.deliver(this.make());\n    private int deliver(Sender sender) => sender.send();\n    private Sender make() => new Late();\n}\n",
    );

    assert!(reaches(&reach, "App\\Late", "send"));
}
