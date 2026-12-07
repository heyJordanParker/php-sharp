#![allow(clippy::expect_used, clippy::missing_panics_doc)]

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use mago_analyzer::external::ExternalAnalyzer;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings as AnalyzerSettings;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_orchestrator::service::incremental_analysis::compile::Compilation;
use mago_orchestrator::service::incremental_analysis::compile::CompiledFiles;
use mago_orchestrator::service::incremental_analysis::compile::Folder;
use mago_php_version::PHPVersion;
use mago_reporting::IssueCollection;
use mago_server::Server;
use mago_server::Settings;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_bridge::unit::header;
use mago_syntax::settings::ParserSettings;

use crate::common;

const USER: &str = "<?php\nfunction use_box(Box $box): int { return $box->value(); }\n";

const BOX: &str = "<?php\nfinal class Box { public function value(): int { return 1; } }\n";

fn database(files: &[(&'static str, &str)]) -> Database<'static> {
    let mut database = Database::new(common::database_configuration("/server-proof", vec![Cow::Borrowed(b"src")]));
    for (name, contents) in files {
        database.add(File::new(
            Cow::Borrowed(name.as_bytes()),
            FileType::Host,
            None,
            Cow::Owned(contents.as_bytes().to_vec()),
        ));
    }

    database
}

fn server(repository: &Path, database: Database<'static>) -> Server {
    server_with(repository, database, AnalyzerSettings::new(PHPVersion::PHP85))
}

fn server_with(repository: &Path, database: Database<'static>, analyzer_settings: AnalyzerSettings) -> Server {
    let host = common::host(
        &repository.join("composer/tests/Sdk/Fixtures/analyzer-server-worker.php"),
        common::NO_DEADLINE,
        common::NO_DEADLINE,
        &[],
    );
    let analyzer = ExternalAnalyzer::initialize([host], PHPVersion::PHP85, &[], false)
        .expect("server proof analyzer should initialize");
    let mut registry = PluginRegistry::with_library_providers();
    registry.set_external_analyzer(Arc::new(ExternalAnalyzerHandle::ready(analyzer)));

    let settings = Settings {
        parser: ParserSettings::default(),
        analyzer: analyzer_settings,
        plugin_registry: Arc::new(registry),
        use_progress_bars: false,
        autoloader: None,
    };

    Server::new(database, Default::default, settings)
}

fn codes(issues: &IssueCollection) -> BTreeMap<String, Vec<String>> {
    let mut codes = BTreeMap::<String, Vec<String>>::new();
    for issue in issues.iter() {
        codes.entry(issue.code.clone().unwrap_or_default()).or_default().push(issue.message.clone());
    }
    codes
}

#[test]
fn a_scan_only_server_reports_only_the_before_analysis_issues() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let files = [
        ("src/marker.php", "<?php\nconst PROOF_BEFORE = 1;\n"),
        ("src/broken.php", "<?php\nfunction broken(): int { return 'text'; }\n"),
    ];

    let full = codes(&server(repository, database(&files)).analyze().expect("full analysis").issues);
    assert!(full.contains_key("invalid-return-statement"), "a full analysis analyzes files: {full:#?}");

    let scanned = codes(&server(repository, database(&files)).scan_only().analyze().expect("scan").issues);
    assert_eq!(scanned.keys().collect::<Vec<_>>(), ["server-proof/before"], "{scanned:#?}");
}

#[test]
fn a_failed_analysis_resets_the_server_so_the_next_answers_like_a_fresh_one() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut warm = server(
        repository,
        database(&[("src/user.php", USER), ("src/box.php", BOX), ("src/flag.php", "<?php\nconst PROOF_OK = 1;\n")]),
    );
    warm.analyze().expect("initial analysis");

    let flag = FileId::new(b"src/flag.php");
    warm.database_mut().update(flag, Cow::Borrowed(b"<?php\nconst PROOF_FAIL = 1;\n"));
    assert!(warm.analyze_incremental(&[flag]).is_err(), "the after-analysis hook fails the pass");

    let user = FileId::new(b"src/user.php");
    let edited = "<?php\nfunction use_box(Box $box): int { return $box->value() + 1; }\n";
    warm.database_mut().update(flag, Cow::Borrowed(b"<?php\nconst PROOF_OK = 1;\n"));
    warm.database_mut().update(user, Cow::Borrowed(edited.as_bytes()));
    let recovered = codes(&warm.analyze_incremental(&[flag, user]).expect("recovered analysis").issues);

    let fresh = codes(
        &server(
            repository,
            database(&[
                ("src/user.php", edited),
                ("src/box.php", BOX),
                ("src/flag.php", "<?php\nconst PROOF_OK = 1;\n"),
            ]),
        )
        .analyze()
        .expect("fresh analysis")
        .issues,
    );
    assert_eq!(recovered, fresh);
}

/// Declaring `PROOF_REFERENCE` gives the before-analysis hook a new reference, so the warm pass analyzes every file
/// again, the unchanged `Broken` too. Under `diff`, as `mago analyze --watch` analyzes, `Broken` keeps its issue.
#[test]
fn a_warm_pass_whose_before_analysis_references_changed_reports_what_a_fresh_pass_reports() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let broken = "<?php\nfinal class Broken { public function value(): int { return 'text'; } }\n";
    let watch = || AnalyzerSettings { diff: true, ..AnalyzerSettings::new(PHPVersion::PHP85) };
    let mut warm = server_with(
        repository,
        database(&[("src/box.php", BOX), ("src/broken.php", broken), ("src/flag.php", "<?php\nconst PROOF_OK = 1;\n")]),
        watch(),
    );
    warm.analyze().expect("initial analysis");

    let flag = FileId::new(b"src/flag.php");
    let referencing = "<?php\nconst PROOF_REFERENCE = 1;\n";
    warm.database_mut().update(flag, Cow::Borrowed(referencing.as_bytes()));
    let after = codes(&warm.analyze_incremental(&[flag]).expect("analysis after the references changed").issues);

    let fresh = codes(
        &server_with(
            repository,
            database(&[("src/box.php", BOX), ("src/broken.php", broken), ("src/flag.php", referencing)]),
            watch(),
        )
        .analyze()
        .expect("fresh analysis")
        .issues,
    );
    assert!(fresh.contains_key("invalid-return-statement"), "Broken returns a string: {fresh:#?}");
    assert_eq!(after, fresh);
}

/// A whole-run rule's errors stay in each warm pass that edits one file, as the watch runs one: a body edit, a signature
/// edit, and a write that reverts both. One rule reports a route two other files declare, and one reports each class
/// whose code reaches the module class `Settings`, the edited `PhoneFunction` and the unedited `DateFunction` among
/// them. Each pass reports what a fresh pass of the same tree reports, under `diff`, as `mago analyze --watch` analyzes.
#[test]
fn a_warm_pass_that_edits_one_file_keeps_every_whole_run_rule_s_errors() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let watch = || AnalyzerSettings { diff: true, ..AnalyzerSettings::new(PHPVersion::PHP85) };
    let unedited = [
        ("src/orders.php", "<?php\n// route: /orders\nfunction orders(): int { return 1; }\n"),
        ("src/refunds.php", "<?php\n// route: /orders\nfunction refunds(): int { return 2; }\n"),
        (
            "src/settings.php",
            "<?php\n// module: Settings\nfinal class Settings { public static function current(): self { return new self(); } }\n",
        ),
        (
            "src/date.php",
            "<?php\nfinal class DateFunction { public function settings(): Settings { return Settings::current(); } }\n",
        ),
    ];
    let phone = |name: &str, parameter: &str| {
        format!(
            "<?php\nfinal class PhoneFunction {{\n    public function invoke(): Settings {{ return Settings::current(); }}\n    public function expressionName({parameter}): string {{ return '{name}'; }}\n}}\n"
        )
    };
    let tree = |phone: &str| {
        let mut files: Vec<(&'static str, String)> =
            unedited.iter().map(|(name, contents)| (*name, (*contents).to_owned())).collect();
        files.push(("src/phone.php", phone.to_owned()));
        files
    };
    let fresh = |phone: &str| {
        let files = tree(phone);
        let files: Vec<(&'static str, &str)> =
            files.iter().map(|(name, contents)| (*name, contents.as_str())).collect();
        codes(&server_with(repository, database(&files), watch()).analyze().expect("fresh analysis").issues)
    };

    let original = phone("phone", "");
    let files = tree(&original);
    let files: Vec<(&'static str, &str)> = files.iter().map(|(name, contents)| (*name, contents.as_str())).collect();
    let mut warm = server_with(repository, database(&files), watch());
    let initial = codes(&warm.analyze().expect("initial analysis").issues);
    assert_eq!(initial.get("server-proof/duplicate-route").map(Vec::len), Some(1), "{initial:#?}");
    assert_eq!(
        initial.get("server-proof/reach"),
        Some(&vec![
            "`datefunction` reaches the module class `Settings`.".to_owned(),
            "`datefunction::settings` reaches the module class `Settings`.".to_owned(),
            "`phonefunction` reaches the module class `Settings`.".to_owned(),
            "`phonefunction::invoke` reaches the module class `Settings`.".to_owned(),
        ]),
        "{initial:#?}"
    );
    assert_eq!(initial, fresh(&original));

    let phone_file = FileId::new(b"src/phone.php");
    for edited in [phone("tel", ""), phone("tel", "int $digits = 0"), original] {
        warm.database_mut().update(phone_file, Cow::Owned(edited.clone().into_bytes()));
        let after = codes(&warm.analyze_incremental(&[phone_file]).expect("warm analysis").issues);
        assert_eq!(after, fresh(&edited), "after the edit to `{edited}`");
    }
}

/// An after-file hook's error in another file stays while its hook's file stays: the hook of `src/audit.php` reports
/// in `src/date.php`, and each warm pass analyzes one of the two files again, an edit of `src/date.php` alone, one of
/// `src/audit.php` that keeps the mark, and `src/date.php` again, until an edit of `src/audit.php` drops the mark and
/// its error. Each pass reports what a fresh pass of the same tree reports, under `diff`, as `mago analyze --watch`
/// analyzes.
#[test]
fn an_after_file_error_in_another_file_stays_until_its_hook_s_file_drops_it() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let watch = || AnalyzerSettings { diff: true, ..AnalyzerSettings::new(PHPVersion::PHP85) };
    let audit = |body: &str| format!("<?php\n{body}\nfunction audit(): int {{ return 1; }}\n");
    let date = |returned: &str| format!("<?php\nfunction date_of(): int {{ return {returned}; }}\n");
    let (audit_file, date_file) = (FileId::new(b"src/audit.php"), FileId::new(b"src/date.php"));
    let mut tree = (audit("// audits: src/date.php"), date("1"));
    let mut warm = server_with(repository, database(&[("src/audit.php", &tree.0), ("src/date.php", &tree.1)]), watch());
    let initial = codes(&warm.analyze().expect("initial analysis").issues);
    assert_eq!(
        initial.get("server-audit/audited"),
        Some(&vec!["`src/audit.php` audits this file.".to_owned()]),
        "{initial:#?}"
    );

    let edits = [
        (date_file, date("2")),
        (audit_file, audit("// audits: src/date.php\n// edited")),
        (date_file, date("3")),
        (audit_file, audit("// audits nothing")),
    ];
    for (file, contents) in edits {
        if file == audit_file {
            tree.0.clone_from(&contents);
        } else {
            tree.1.clone_from(&contents);
        }

        warm.database_mut().update(file, Cow::Owned(contents.clone().into_bytes()));
        let after = codes(&warm.analyze_incremental(&[file]).expect("warm analysis").issues);
        let fresh = codes(
            &server_with(repository, database(&[("src/audit.php", &tree.0), ("src/date.php", &tree.1)]), watch())
                .analyze()
                .expect("fresh analysis")
                .issues,
        );
        assert_eq!(after, fresh, "after the edit {contents:?}");
    }
}

/// The messages the reading hook reports under `code`.
fn reads(issues: &IssueCollection, code: &str) -> Vec<String> {
    let code = format!("server-reads/{code}");
    issues
        .iter()
        .filter(|issue| issue.code.as_deref() == Some(code.as_str()))
        .map(|issue| issue.message.clone())
        .collect()
}

#[test]
fn a_hook_that_read_a_class_runs_again_when_the_class_signature_changes_and_not_after_a_body_edit() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server =
        server(repository, database(&[("src/reader.php", "<?php\n// reads: Box::value\n"), ("src/box.php", BOX)]));
    let first = server.analyze().expect("initial analysis").issues;
    assert_eq!(reads(&first, "read"), ["Run 1: `Box::value` is Public."]);

    let box_file = FileId::new(b"src/box.php");
    server
        .database_mut()
        .update(box_file, Cow::Borrowed(b"<?php\nfinal class Box { public function value(): int { return 2; } }\n"));
    let body = server.analyze_incremental(&[box_file]).expect("analysis after a body edit").issues;
    assert_eq!(reads(&body, "read"), ["Run 1: `Box::value` is Public."], "a body edit leaves the read alone");

    server
        .database_mut()
        .update(box_file, Cow::Borrowed(b"<?php\nfinal class Box { private function value(): int { return 2; } }\n"));
    let hidden = server.analyze_incremental(&[box_file]).expect("analysis after a visibility change").issues;
    assert_eq!(reads(&hidden, "read"), ["Run 2: `Box::value` is Private."]);
}

#[test]
fn a_hook_that_read_a_class_runs_again_when_the_class_changes_and_not_for_a_function_of_its_name() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(
        repository,
        database(&[
            ("src/finder.php", "<?php\n// finds: Foo\n"),
            ("src/foo_class.php", "<?php\nfinal class Foo {}\n"),
            ("src/foo_function.php", "<?php\nfunction foo(): int { return 1; }\n"),
        ]),
    );
    let first = server.analyze().expect("initial analysis").issues;
    assert_eq!(reads(&first, "find"), ["Run 1: `Foo` is found."]);

    let function_file = FileId::new(b"src/foo_function.php");
    server.database_mut().update(function_file, Cow::Borrowed(b"<?php\nfunction foo(): string { return ''; }\n"));
    let function = server.analyze_incremental(&[function_file]).expect("analysis after the function changed").issues;
    assert_eq!(
        reads(&function, "find"),
        ["Run 1: `Foo` is found."],
        "a function of the class's name leaves the read alone"
    );

    let class_file = FileId::new(b"src/foo_class.php");
    server
        .database_mut()
        .update(class_file, Cow::Borrowed(b"<?php\nfinal class Foo { public function size(): int { return 0; } }\n"));
    let class = server.analyze_incremental(&[class_file]).expect("analysis after the class changed").issues;
    assert_eq!(reads(&class, "find"), ["Run 2: `Foo` is found."]);
}

#[test]
fn a_hook_that_read_a_method_as_a_function_like_runs_again_when_its_return_type_changes_and_not_for_another_method() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server =
        server(repository, database(&[("src/caller.php", "<?php\n// calls: Box::value\n"), ("src/box.php", BOX)]));
    let first = server.analyze().expect("initial analysis").issues;
    assert_eq!(reads(&first, "call"), ["Run 1: `Box::value` is found."]);

    let box_file = FileId::new(b"src/box.php");
    server.database_mut().update(
        box_file,
        Cow::Borrowed(
            b"<?php\nfinal class Box { public function value(): int { return 1; } public function size(): int { return 0; } }\n",
        ),
    );
    let other = server.analyze_incremental(&[box_file]).expect("analysis after another method changed").issues;
    assert_eq!(reads(&other, "call"), ["Run 1: `Box::value` is found."], "another method leaves the read alone");

    server.database_mut().update(
        box_file,
        Cow::Borrowed(
            b"<?php\nfinal class Box { public function value(): string { return ''; } public function size(): int { return 0; } }\n",
        ),
    );
    let changed = server.analyze_incremental(&[box_file]).expect("analysis after a return type change").issues;
    assert_eq!(reads(&changed, "call"), ["Run 2: `Box::value` is found."]);
}

/// A PHP# parameter whose function type states no effects carries the codex's last flag, bit 63, which a hook reads
/// with every other flag of the method.
#[test]
fn a_hook_reads_a_method_that_takes_a_function_with_every_flag() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let calls =
        "namespace App;\n\npublic class Calls\n{\n    public static int apply(Function<int(int)> f) => f(1);\n}\n";
    let mut server = server(
        repository,
        database(&[("src/reader.php", "<?php\n// reads: App\\Calls::apply\n"), ("src/Calls.sharp", calls)]),
    );
    let issues = server.analyze().expect("the analysis reads the method").issues;
    assert_eq!(reads(&issues, "read"), ["Run 1: `App\\Calls::apply` is Public. `$f` takes on effects."]);
}

/// A hook tells a method the compiler generates from one the source writes: a `[Tag]` variant's `parse` is generated,
/// and a static method the enum writes is not.
#[test]
fn a_hook_reads_whether_the_compiler_generated_a_method() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let outcome = "namespace App;\n\nimport Sharp.Tag;\n\n[Tag(\"status\")]\npublic enum Outcome\n{\n    case Paid(string transaction);\n\n    public static Outcome settled(string transaction) => Outcome.Paid(transaction);\n}\n";
    let mut server = server(
        repository,
        database(&[
            ("src/parse.php", "<?php\n// reads: App\\Outcome\\Paid::parse\n"),
            ("src/settled.php", "<?php\n// reads: App\\Outcome::settled\n"),
            ("src/Outcome.sharp", outcome),
        ]),
    );
    let issues = server.analyze().expect("the analysis reads the methods").issues;
    // The worker reads the two files in any order, so each read is compared without its run.
    let mut read: Vec<String> = reads(&issues, "read")
        .iter()
        .map(|message| message.split_once(": ").map_or_else(|| message.clone(), |(_, read)| read.to_owned()))
        .collect();
    read.sort();
    assert_eq!(
        read,
        ["`App\\Outcome::settled` is Public.", "`App\\Outcome\\Paid::parse` is Public. It is generated.",]
    );
}

#[test]
fn a_hook_that_listed_classes_sees_a_new_class_on_the_next_run_and_does_not_run_after_a_body_edit() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server =
        server(repository, database(&[("src/lister.php", "<?php\n// lists: classes\n"), ("src/box.php", BOX)]));
    let first = server.analyze().expect("initial analysis").issues;
    assert_eq!(reads(&first, "listing"), ["Run 1: classes Box."]);

    let box_file = FileId::new(b"src/box.php");
    server
        .database_mut()
        .update(box_file, Cow::Borrowed(b"<?php\nfinal class Box { public function value(): int { return 2; } }\n"));
    let body = server.analyze_incremental(&[box_file]).expect("analysis after a body edit").issues;
    assert_eq!(reads(&body, "listing"), ["Run 1: classes Box."], "a body edit leaves the listing alone");

    let crate_file = FileId::new(b"src/crate.php");
    server.database_mut().add(File::new(
        Cow::Borrowed(b"src/crate.php"),
        FileType::Host,
        None,
        Cow::Borrowed(b"<?php\nfinal class Crate {}\n"),
    ));
    let added = server.analyze_incremental(&[crate_file]).expect("analysis after a new class").issues;
    assert_eq!(reads(&added, "listing"), ["Run 2: classes Box, Crate."]);

    server.database_mut().delete(crate_file);
    let removed = server.analyze_incremental(&[crate_file]).expect("analysis after a removed class").issues;
    assert_eq!(reads(&removed, "listing"), ["Run 3: classes Box."]);
}

/// The messages reported under `code`, sorted, since files analyzed together report in any order.
fn reported(issues: &IssueCollection, code: &str) -> Vec<String> {
    let mut messages: Vec<String> =
        issues.iter().filter(|issue| issue.code.as_deref() == Some(code)).map(|issue| issue.message.clone()).collect();
    messages.sort();
    messages
}

/// The messages the owners hook reports.
fn owners(issues: &IssueCollection) -> Vec<String> {
    reported(issues, "server-owners/owners")
}

/// The attribute the owners hook lists the methods of.
const OWNER: &str = "<?php\n#[Attribute]\nfinal class Owner {}\n";

/// `Order` has an `#[Owner]` method, and `Invoice` has `invoice` before its `account`.
fn models(invoice: &str) -> String {
    format!(
        "<?php\nfinal class Order\n{{\n    #[Owner]\n    public function account(): int {{ return 1; }}\n}}\nfinal class Invoice\n{{\n{invoice}    public function account(): int {{ return 1; }}\n}}\n"
    )
}

/// The messages the reading hook reports under `comparison`, sorted, since files analyzed together report in any order.
fn comparisons(issues: &IssueCollection) -> Vec<String> {
    let mut messages = reads(issues, "comparison");
    messages.sort();
    messages
}

/// Two files whose hook compares `Box`: the worker answers the second file's comparison from its cache.
#[test]
fn hooks_that_compared_a_class_run_again_when_the_class_changes_parent_and_not_after_a_body_edit() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(
        repository,
        database(&[
            ("src/billing.php", "<?php\n// compares: Box\n"),
            ("src/payroll.php", "<?php\n// compares: Box\n"),
            ("src/base.php", "<?php\nclass Base {}\n"),
            ("src/box.php", BOX),
        ]),
    );
    let first = server.analyze().expect("initial analysis").issues;
    assert_eq!(comparisons(&first), ["Run 1: `Box` is not a `Base`.", "Run 2: `Box` is not a `Base`."]);

    let box_file = FileId::new(b"src/box.php");
    server
        .database_mut()
        .update(box_file, Cow::Borrowed(b"<?php\nfinal class Box { public function value(): int { return 2; } }\n"));
    let body = server.analyze_incremental(&[box_file]).expect("analysis after a body edit").issues;
    assert_eq!(comparisons(&body), comparisons(&first), "a body edit leaves the comparisons alone");

    server.database_mut().update(
        box_file,
        Cow::Borrowed(b"<?php\nfinal class Box extends Base { public function value(): int { return 2; } }\n"),
    );
    let extended = server.analyze_incremental(&[box_file]).expect("analysis after a parent change").issues;
    assert_eq!(comparisons(&extended), ["Run 3: `Box` is a `Base`.", "Run 4: `Box` is a `Base`."]);
}

/// The model whose `total` return type the fixture's provider gives `Query::total`.
fn order(returned: &str) -> String {
    format!(
        "<?php\n\nnamespace App\\Models;\n\nfinal class Order\n{{\n    public int $count = 0;\n\n    public function total(): {returned}\n    {{\n        return {};\n    }}\n}}\n",
        if returned == "int" { "1" } else { "'1'" }
    )
}

const QUERY: &str = "<?php\n\nnamespace App\\Models;\n\nfinal class Query\n{\n    public function total(): mixed\n    {\n        return null;\n    }\n\n    public function models(): mixed\n    {\n        return null;\n    }\n\n    public function billable(): mixed\n    {\n        return null;\n    }\n}\n";

/// A PHP# file whose `int` return holds only while the provider answers `Query::total` with `int`.
const REVENUE: &str = "namespace App;\n\nimport App.Models.Query;\n\nextern Query uses none;\n\npublic class Revenue\n{\n    public int total(Query query)\n    {\n        return query.total();\n    }\n}\n";

fn shop(order: &str) -> Database<'static> {
    database(&[("app/Models/Order.php", order), ("app/Models/Query.php", QUERY), ("app/Revenue.sharp", REVENUE)])
}

#[test]
fn a_file_whose_type_a_provider_read_from_a_class_is_analyzed_again_when_the_class_signature_changes() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut warm = server(repository, shop(&order("int")));
    let first = codes(&warm.analyze().expect("initial analysis").issues);
    assert!(!first.contains_key("invalid-return-statement"), "the provider answers int: {first:#?}");

    let order_file = FileId::new(b"app/Models/Order.php");
    let edited = order("string");
    warm.database_mut().update(order_file, Cow::Owned(edited.clone().into_bytes()));
    let after = codes(&warm.analyze_incremental(&[order_file]).expect("analysis after a signature change").issues);

    let fresh = codes(&server(repository, shop(&edited)).analyze().expect("fresh analysis").issues);
    assert!(fresh.contains_key("invalid-return-statement"), "the provider answers string: {fresh:#?}");
    assert_eq!(after, fresh);
}

/// Each input `server` names for its one compiled PHP# file, stamped from the database, and the file's bytes.
fn compiled(server: &mut Server) -> (BTreeMap<String, Option<Input>>, Vec<u8>) {
    let database = server.database().read_only();
    let inputs = std::sync::Mutex::new(BTreeMap::new());
    let ((compiled, _), _) = server
        .compile(
            Folder {
                last: CompiledFiles::default(),
                compiled: &|_| Ok(None),
                intact: &mut |_| false,
                write: &|_, bytes| bytes,
            },
            None,
            |path| {
                let input = database.get(&FileId::new(path)).ok().map(|file| Input {
                    path: path.to_vec(),
                    size: u64::from(file.size),
                    mtime_ns: 0,
                    hash: file.source_hash(),
                    declarations_hash: [0; 16],
                });
                inputs.lock().unwrap().insert(String::from_utf8_lossy(path).into_owned(), input.clone());
                Ok(input)
            },
            |_, _, _| Ok(Default::default()),
            &Library::default(),
            |issues| issues,
        )
        .expect("the compile runs");
    let [(_, Compilation::Accepted(bytes))] = compiled.as_slice() else {
        panic!("the PHP# file is not accepted: {compiled:?}");
    };

    (inputs.into_inner().unwrap(), bytes.clone())
}

#[test]
fn a_sharp_file_whose_type_a_provider_read_from_a_model_lists_the_model_among_its_inputs() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(repository, shop(&order("int")));
    server.analyze().expect("initial analysis");
    let (before, before_bytes) = compiled(&mut server);
    assert!(before.contains_key("app/Models/Order.php"), "the model the provider read: {:?}", before.keys());

    let order_file = FileId::new(b"app/Models/Order.php");
    let edited = order("int").replace("return 1;", "return 2;");
    server.database_mut().update(order_file, Cow::Owned(edited.into_bytes()));
    server.analyze_incremental(&[order_file]).expect("analysis after a body edit");
    let (after, after_bytes) = compiled(&mut server);

    assert_ne!(before["app/Models/Order.php"], after["app/Models/Order.php"]);
    assert_eq!(header(&before_bytes).expect("a header").key, header(&after_bytes).expect("a header").key);
    assert_ne!(before_bytes, after_bytes, "the compiled file holds the model's new stamp");
}

#[test]
fn changing_a_property_type_of_the_model_a_provider_read_gives_the_sharp_file_a_new_key() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(repository, shop(&order("int")));
    server.analyze().expect("initial analysis");
    let (_, before) = compiled(&mut server);

    let order_file = FileId::new(b"app/Models/Order.php");
    let edited = order("int").replace("public int $count = 0;", "public string $count = '';");
    server.database_mut().update(order_file, Cow::Owned(edited.into_bytes()));
    server.analyze_incremental(&[order_file]).expect("analysis after a property type change");
    let (_, after) = compiled(&mut server);

    assert_ne!(header(&before).expect("a header").key, header(&after).expect("a header").key);
}

#[test]
fn changing_a_property_type_of_the_parent_of_the_model_a_provider_read_gives_the_sharp_file_a_new_key() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let parent = "<?php\n\nnamespace App\\Models;\n\nclass Model\n{\n    public int $count = 0;\n}\n";
    let order = order("int").replace("final class Order\n", "final class Order extends Model\n");
    let order = order.replace("    public int $count = 0;\n\n", "");
    let mut server = server(
        repository,
        database(&[
            ("app/Models/Model.php", parent),
            ("app/Models/Order.php", &order),
            ("app/Models/Query.php", QUERY),
            ("app/Revenue.sharp", REVENUE),
        ]),
    );
    server.analyze().expect("initial analysis");
    let (_, before) = compiled(&mut server);

    let parent_file = FileId::new(b"app/Models/Model.php");
    let edited = parent.replace("public int $count = 0;", "public string $count = '';");
    server.database_mut().update(parent_file, Cow::Owned(edited.into_bytes()));
    server.analyze_incremental(&[parent_file]).expect("analysis after a parent's property type change");
    let (_, after) = compiled(&mut server);

    assert_ne!(header(&before).expect("a header").key, header(&after).expect("a header").key);
}

/// A PHP# file whose `int` return holds only while the provider, which lists every class to answer, answers
/// `Query::models` with `int`.
const CATALOG: &str = "namespace App;\n\nimport App.Models.Query;\n\nextern Query uses none;\n\npublic class Catalog\n{\n    public int models(Query query)\n    {\n        return query.models();\n    }\n}\n";

#[test]
fn adding_a_class_to_the_classes_a_provider_listed_gives_the_sharp_file_a_new_key() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(repository, database(&[("app/Models/Query.php", QUERY), ("app/Catalog.sharp", CATALOG)]));
    server.analyze().expect("initial analysis");
    let (_, before) = compiled(&mut server);

    let invoice = server.database_mut().add(File::new(
        Cow::Borrowed(b"app/Models/Invoice.php"),
        FileType::Host,
        None,
        Cow::Borrowed(b"<?php\n\nnamespace App\\Models;\n\nfinal class Invoice {}\n"),
    ));
    server.analyze_incremental(&[invoice]).expect("analysis after a new class");
    let (_, after) = compiled(&mut server);

    assert_ne!(header(&before).expect("a header").key, header(&after).expect("a header").key);
}

/// The model the fixture's provider compares against `App\Models\Model`, declared with `parent` as its parent class.
fn order_extending(parent: &str) -> String {
    format!("<?php\n\nnamespace App\\Models;\n\nfinal class Order extends {parent} {{}}\n")
}

/// A PHP# file whose `int` return the provider answers by asking whether `Order` is a `Model`.
const BILLING: &str = "namespace App;\n\nimport App.Models.Query;\n\nextern Query uses none;\n\npublic class Billing\n{\n    public int billable(Query query)\n    {\n        return query.billable();\n    }\n}\n";

#[test]
fn changing_the_parent_of_a_model_a_provider_compared_changes_the_sharp_file_inputs_and_key() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(
        repository,
        database(&[
            ("app/Models/Model.php", "<?php\n\nnamespace App\\Models;\n\nclass Model {}\n"),
            ("app/Models/Record.php", "<?php\n\nnamespace App\\Models;\n\nclass Record {}\n"),
            ("app/Models/Order.php", &order_extending("Model")),
            ("app/Models/Query.php", QUERY),
            ("app/Billing.sharp", BILLING),
        ]),
    );
    server.analyze().expect("initial analysis");
    let (before, before_bytes) = compiled(&mut server);
    assert!(before.contains_key("app/Models/Order.php"), "the model the provider compared: {:?}", before.keys());

    let order_file = FileId::new(b"app/Models/Order.php");
    server.database_mut().update(order_file, Cow::Owned(order_extending("Record").into_bytes()));
    server.analyze_incremental(&[order_file]).expect("analysis after a parent change");
    let (after, after_bytes) = compiled(&mut server);

    assert_ne!(before["app/Models/Order.php"], after["app/Models/Order.php"]);
    assert_ne!(header(&before_bytes).expect("a header").key, header(&after_bytes).expect("a header").key);
}

/// `Line`, with an `#[Relation]` method for each of `relations`.
fn lines(relations: &[&str]) -> String {
    let methods: String = relations
        .iter()
        .map(|relation| format!("    #[\\Relation]\n    public function {relation}(): int {{ return 1; }}\n"))
        .collect();
    format!("<?php\n\nnamespace App\\Models;\n\nfinal class Line\n{{\n{methods}}}\n")
}

/// A PHP# file whose `int` return holds only while the relations plugin's provider answers `Order::$items` with `int`.
const ORDERS: &str = "namespace App;\n\nimport App.Models.Order;\n\nextern Order uses none;\n\npublic class Orders\n{\n    public int count(Order order)\n    {\n        return order.items;\n    }\n}\n";

/// The relations provider answers `Order::$items` when it is asked, from `Line` and a search of the methods with a
/// `#[Relation]`. What it read can change the PHP# file's code, so the file declaring `Line` is among its inputs, and a
/// relation that joins the search gives the file a new key.
#[test]
fn a_sharp_file_whose_type_a_provider_answered_from_a_method_search_lists_the_class_it_read_among_its_inputs() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let mut server = server(
        repository,
        database(&[
            ("app/Models/Relation.php", "<?php\n\n#[Attribute]\nfinal class Relation {}\n"),
            ("app/Models/Line.php", &lines(&["order"])),
            (
                "app/Models/Order.php",
                "<?php\n\nnamespace App\\Models;\n\nfinal class Order\n{\n    public function __get(string $name): mixed\n    {\n        return 1;\n    }\n}\n",
            ),
            ("app/Orders.sharp", ORDERS),
        ]),
    );
    server.analyze().expect("initial analysis");
    let (before, before_bytes) = compiled(&mut server);
    assert!(
        before.contains_key("app/Models/Line.php"),
        "the file of the relation the plugin read: {:?}",
        before.keys()
    );

    let line_file = FileId::new(b"app/Models/Line.php");
    server.database_mut().update(line_file, Cow::Owned(lines(&["order", "product"]).into_bytes()));
    server.analyze_incremental(&[line_file]).expect("analysis after a relation joins");
    let (after, after_bytes) = compiled(&mut server);

    assert_ne!(before["app/Models/Line.php"], after["app/Models/Line.php"]);
    assert_ne!(header(&before_bytes).expect("a header").key, header(&after_bytes).expect("a header").key);
}

/// A PHP# file whose class declaration the owners hook answers from the listing it kept.
const REPORT: &str = "namespace App;\n\npublic class Report\n{\n    // owners: Invoice\n}\n";

/// The inputs and the key of `app/Report.sharp`, and the owners hook's reports, from a server whose node hooks run in
/// `app/Report.sharp` alone, as `mago compile` runs them in its PHP# files, with `invoice` before `Invoice::account`.
fn compiled_report(repository: &Path, invoice: &str) -> (Vec<String>, [u8; 16], Vec<String>) {
    let files = [
        ("app/owner.php", OWNER.to_owned()),
        ("app/models.php", models(invoice)),
        ("app/orders.php", "<?php\n// owners: Order\nfinal class OrderReport {}\n".to_owned()),
        ("app/Report.sharp", REPORT.to_owned()),
    ];
    let mut database = Database::new(common::database_configuration("/server-proof", vec![Cow::Borrowed(b"app")]));
    for (name, contents) in files {
        database.add(File::new(
            Cow::Borrowed(name.as_bytes()),
            FileType::Host,
            Some(Path::new("/server-proof").join(name)),
            Cow::Owned(contents.into_bytes()),
        ));
    }
    let mut server = server(repository, database).scoped_to(|file| file.name.as_ref() == b"app/Report.sharp");
    let reports = owners(&server.analyze().expect("the analysis runs").issues);
    let (inputs, bytes) = compiled(&mut server);

    (inputs.into_keys().collect(), header(&bytes).expect("a header").key, reports)
}

/// The owners hook answers `app/Report.sharp` from the listing it reads, which decides only the issue it reports. So
/// the listing enters the PHP# file's key, which changes when a method joins the listing and stays when an edit leaves
/// the listing as it was, and none of the files it lists from is an input: their edits never make the file stale.
#[test]
fn a_compile_keys_the_listing_its_hooks_read_and_lists_none_of_its_files_among_the_inputs() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let (inputs, key, reports) = compiled_report(repository, "");
    let (same_inputs, same_key, _) = compiled_report(repository, "    public function total(): int { return 2; }\n");
    let (owned_inputs, owned_key, owned_reports) = compiled_report(repository, "    #[Owner]\n");

    assert_eq!(
        reports,
        ["Run 1 of `app/Report.sharp`: `Invoice` is not owned."],
        "the hook runs in the PHP# file alone"
    );
    assert_eq!(owned_reports, ["Run 1 of `app/Report.sharp`: `Invoice` is owned."]);
    assert_eq!(inputs, ["app/Module.sharp", "app/Report.sharp", "composer.lock"]);
    assert_eq!(same_inputs, inputs);
    assert_eq!(owned_inputs, inputs);
    assert_eq!(same_key, key, "an edit that leaves the listing as it was keeps the key");
    assert_ne!(owned_key, key, "a method that joins the listing gives a new key");
}

/// A file the metadata hook describes `Shelf` in, a class with a typed property, and a method with an attribute, a
/// parameter with a default and a nullable return.
const SHELF: &str = "<?php\n// describes: Shelf\n\n#[Attribute]\nfinal class Tag\n{\n    public function __construct(public string $name) {}\n}\n\nfinal class Shelf\n{\n    /** @var list<int> */\n    public array $counts = [];\n\n    #[Tag('stock')]\n    public function stock(int $limit = 3): ?string\n    {\n        return null;\n    }\n}\n";

/// A hook reads a class-like, its properties and the methods a search of it finds from the codebase, each with every
/// field the analysis knows.
#[test]
fn a_hook_reads_a_class_its_properties_and_its_methods_with_every_field() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let issues = server(repository, database(&[("src/shelf.php", SHELF)])).analyze().expect("analysis").issues;
    let descriptions = issues
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("server-metadata/description"))
        .map(|issue| issue.message.clone())
        .collect::<Vec<_>>();

    assert_eq!(
        descriptions,
        [
            "ClassLikeMetadata{name: 'shelf', originalName: 'Shelf', kind: Class_, \
             location: SourceLocation{file: 'src/shelf.php', span: Span{start: 117, end: 300}}, \
             nameLocation: SourceLocation{file: 'src/shelf.php', span: Span{start: 129, end: 134}}, \
             flags: MetadataFlags{bits: 16450}, directParentClass: NULL, directParentInterfaces: {}, \
             parentInterfaces: {}, parentClasses: {}, requiredExtends: {}, requiredImplements: {}, usedTraits: {}, \
             unresolvedHierarchyDependencies: {}, methods: {0: 'stock'}, pseudoMethods: {}, \
             staticPseudoMethods: {}, properties: {0: '$counts'}, magicProperties: {}, constants: {}, \
             enumCases: {}, children: NULL, permittedInheritors: NULL, templates: {}, attributes: {}, \
             typeAliases: {}, mixins: {}, enumType: NULL, sealedMethods: NULL, sealedProperties: NULL, \
             availableVersions: {}}",
            "PropertyMetadata{name: '$counts', location: NULL, nameLocation: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 180, end: 187}}, readVisibility: Public, writeVisibility: Public, \
             declaredType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 174, \
             end: 179}}, type: Type(array, {0: KeyedArrayType{knownItems: NULL, keyType: Type(array-key, \
             {0: ScalarType{kind: ArrayKey, refinement: NULL}}, {populated}), valueType: Type(mixed, \
             {0: MixedType{issetFromLoop: false, nonNull: false, empty: false, truthiness: Undetermined}}, \
             {populated}), nonEmpty: false}}, {populated}), fromDocblock: false, inferred: false}, \
             type: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 150, end: 159}}, \
             type: Type(list, {0: ListType{elementType: Type(int, {0: ScalarType{kind: Integer, \
             refinement: IntegerType{kind: General, minimum: NULL, maximum: NULL}}}, {populated}), \
             knownElements: NULL, knownCount: NULL, nonEmpty: false}}, {populated}), fromDocblock: true, \
             inferred: false}, writeType: NULL, \
             defaultType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 190, \
             end: 192}}, type: Type(list, {0: ListType{elementType: Type(never, {0: SimpleAtomicType{kind: Never}}, \
             {populated}), knownElements: {}, knownCount: 0, nonEmpty: false}}, {populated}), fromDocblock: false, \
             inferred: true}, attributes: {}, flags: MetadataFlags{bits: 536887296}, hooks: {}, \
             availableVersions: {}, isGenerated: false}",
            "MethodMetadataProjection{method: MemberIdentifier{class: 'Shelf', member: 'stock'}, \
             identifier: FunctionLikeIdentifier{kind: Method, name: 'stock', class: 'Shelf', sharp: false, \
             exactNames: false}, fields: 16383, name: 'stock', originalName: 'stock', \
             location: SourceLocation{file: 'src/shelf.php', span: Span{start: 199, end: 298}}, \
             nameLocation: SourceLocation{file: 'src/shelf.php', span: Span{start: 235, end: 240}}, \
             parameters: {0: ParameterMetadata{name: '$limit', location: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 241, end: 255}}, nameLocation: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 245, end: 251}}, \
             declaredType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 241, \
             end: 244}}, type: Type(int, {0: ScalarType{kind: Integer, refinement: IntegerType{kind: General, \
             minimum: NULL, maximum: NULL}}}, {populated}), fromDocblock: false, inferred: false}, \
             type: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 241, end: 244}}, \
             type: Type(int, {0: ScalarType{kind: Integer, refinement: IntegerType{kind: General, minimum: NULL, \
             maximum: NULL}}}, {populated}), fromDocblock: false, inferred: false}, outType: NULL, \
             closureThisType: NULL, defaultType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 252, end: 255}}, type: Type(int, {0: ScalarType{kind: Integer, \
             refinement: IntegerType{kind: Literal, minimum: 3, maximum: 3}}}, {populated}), fromDocblock: false, \
             inferred: true}, attributes: {}, flags: MetadataFlags{bits: 536887296}}}, \
             declaredReturnType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 258, end: 265}}, type: Type(null|string, {0: SimpleAtomicType{kind: Null}, \
             1: ScalarType{kind: String, refinement: StringType{literalKind: General, literalValue: NULL, \
             numeric: false, truthy: false, nonEmpty: false, callable: false, casing: Unspecified}}}, {populated}), \
             fromDocblock: false, inferred: false}, \
             returnType: TypeMetadata{location: SourceLocation{file: 'src/shelf.php', span: Span{start: 258, \
             end: 265}}, type: Type(null|string, {0: SimpleAtomicType{kind: Null}, 1: ScalarType{kind: String, \
             refinement: StringType{literalKind: General, literalValue: NULL, numeric: false, truthy: false, \
             nonEmpty: false, callable: false, casing: Unspecified}}}, {populated}), fromDocblock: false, \
             inferred: false}, templates: {}, attributes: {0: AttributeMetadata{name: 'Tag', \
             location: SourceLocation{file: 'src/shelf.php', span: Span{start: 201, end: 213}}, \
             arguments: {0: AttributeArgumentMetadata{name: NULL, location: SourceLocation{file: 'src/shelf.php', \
             span: Span{start: 205, end: 212}}, nameLocation: NULL, \
             valueLocation: SourceLocation{file: 'src/shelf.php', span: Span{start: 205, end: 212}}, \
             valueType: Type(string, {0: ScalarType{kind: String, refinement: StringType{literalKind: Value, \
             literalValue: 'stock', numeric: false, truthy: true, nonEmpty: true, callable: false, \
             casing: Lowercase}}}, {}), value: ConstantExpression{kind: Literal, value: 'stock', constant: NULL, \
             items: {}, arguments: {}, location: NULL}}}}}, thrownTypes: {}, assertions: {}, ifTrueAssertions: {}, \
             ifFalseAssertions: {}, assertionsInferred: false, globalsAccessed: {}, hasDocblock: false, \
             flags: MetadataFlags{bits: 16448}, availableVersions: {}, visibility: Public, final: false, \
             abstract: false, static: false, constructor: false, whereConstraints: {}}",
        ]
    );
}

/// The bytes of each PHP# file `server` compiles into a folder whose last compile kept `last` and wrote `previous`, by
/// file name, and the record this compile keeps.
fn compiled_keeping(
    server: &mut Server,
    last: CompiledFiles,
    previous: &BTreeMap<String, Vec<u8>>,
) -> (BTreeMap<String, Vec<u8>>, CompiledFiles) {
    let database = server.database().read_only();
    let name = |file_id: &FileId| {
        String::from_utf8_lossy(&database.get(file_id).expect("a compiled file exists").name).into_owned()
    };
    let ((compiled, kept), _) = server
        .compile(
            Folder {
                last,
                compiled: &|file| Ok(previous.get(String::from_utf8_lossy(&file.name).as_ref()).cloned()),
                intact: &mut |_| false,
                write: &|_, bytes| bytes,
            },
            None,
            |_| Ok(None),
            |_, _, _| Ok(Default::default()),
            &Library::default(),
            |issues| issues,
        )
        .expect("the compile runs");
    let compiled = compiled
        .into_iter()
        .map(|(file_id, compilation)| match compilation {
            Compilation::Accepted(bytes) => (name(&file_id), bytes),
            other => panic!("{} is not accepted: {other:?}", name(&file_id)),
        })
        .collect();
    let kept = CompiledFiles::decode(&kept.encode([7; 16], [0; 16]).expect("the record encodes"), [7; 16], [0; 16]);

    (compiled, kept)
}

/// Every PHP# file reads what a host's hooks read, spec section 24, so an edit to the signature of a class a hook
/// read gives a PHP# interface that never names the class a new key, though the edit analyzes no PHP# file again and
/// the interface declares no function type, whose key reads the solved effects. A compile that keeps each file whose
/// key holds then writes what a clean compile of the edited tree writes.
#[test]
fn a_compile_after_an_edit_to_a_declaration_an_extension_reads_matches_a_clean_compile() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let ledger = "namespace App;\n\npublic interface Ledger\n{\n}\n";
    let extended = "<?php\nfinal class Box extends Base { public function value(): int { return 1; } }\n";
    let tree = |boxed: &str| {
        database(&[
            ("src/reader.php", "<?php\n// reads: Box::value\n"),
            ("src/base.php", "<?php\nclass Base {}\n"),
            ("src/box.php", boxed),
            ("src/Ledger.sharp", ledger),
        ])
    };
    let mut warm = server(repository, tree(BOX));
    warm.analyze().expect("initial analysis");
    let (before, last) = compiled_keeping(&mut warm, CompiledFiles::default(), &BTreeMap::new());

    let box_file = FileId::new(b"src/box.php");
    warm.database_mut().update(box_file, Cow::Borrowed(extended.as_bytes()));
    warm.analyze_incremental(&[box_file]).expect("analysis after a parent change");
    let (after, _) = compiled_keeping(&mut warm, last, &before);

    let mut clean = server(repository, tree(extended));
    clean.analyze().expect("clean analysis");
    let (clean, _) = compiled_keeping(&mut clean, CompiledFiles::default(), &BTreeMap::new());
    let key = |compiled: &BTreeMap<String, Vec<u8>>| header(&compiled["src/Ledger.sharp"]).expect("a header").key;
    assert_ne!(key(&before), key(&clean), "the edit changed what the hook read");
    assert_eq!(after, clean);
}
