#![allow(clippy::expect_used, clippy::missing_panics_doc)]

//! Runs `sharp build` on projects with an extension host: on named paths of a project whose extension judges files
//! against each other, and on a project whose host's file fails or logs while it loads.

use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::process::Output;
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;

use mago_database::process;
use serde_json::Value;

use crate::common;

const FIRST: &str = "<?php\n\n// route: /home\nfunction first(): int { return 'text'; }\n";

const SECOND: &str = "<?php\n\n// route: /home\nfunction second(): int { return 2; }\n";

fn workspace(repository: &Path) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary workspace");
    let worker = repository.join("composer/tests/Sdk/Fixtures/analyzer-server-worker.php");
    std::fs::create_dir_all(directory.path().join("src")).expect("src directory");
    std::fs::write(
        directory.path().join("composer.json"),
        serde_json::json!({"autoload": {"classmap": ["src/"]},
            "extra": {"sharp": {"extension-hosts": {"proof": {"file": worker.display().to_string()}}}}})
        .to_string(),
    )
    .expect("composer.json");
    std::fs::write(directory.path().join("src/First.php"), FIRST).expect("first file");
    std::fs::write(directory.path().join("src/Second.php"), SECOND).expect("second file");
    directory
}

fn command(workspace: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sharp"));
    command
        .args(["--no-version-check", "--colors", "never", "build", "--reporting-format", "json"])
        .args(arguments)
        .current_dir(workspace);
    command
}

fn analyze(workspace: &Path, arguments: &[&str]) -> Output {
    process::output(&mut command(workspace, arguments)).expect("mago runs")
}

fn analyze_stdin(workspace: &Path, arguments: &[&str], contents: &str) -> Output {
    let mut child = process::spawn(
        command(workspace, arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()),
    )
    .expect("mago runs");
    child.stdin.take().expect("stdin").write_all(contents.as_bytes()).expect("stdin accepts the buffer");
    child.wait_with_output().expect("mago finishes")
}

/// The first report a `--watch` run prints, taken before the run is stopped.
fn first_watch_report(workspace: &Path, arguments: &[&str]) -> Vec<Value> {
    let mut child =
        process::spawn(command(workspace, arguments).stdout(Stdio::piped()).stderr(Stdio::null())).expect("mago runs");
    let stdout = child.stdout.take().expect("stdout");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let report = serde_json::Deserializer::from_reader(stdout).into_iter::<Value>().next();
        let _ = sender.send(report);
    });

    let report = receiver.recv_timeout(Duration::from_secs(300));
    child.kill().expect("the watch run stops");
    child.wait().expect("the watch run exits");

    let report = report.expect("the watch run reports in time").expect("a report").expect("a JSON report");
    report["issues"].as_array().expect("an issue list").clone()
}

/// The issues of every report the run printed: a project with a PHP# file prints its compile's report first.
fn issues(output: &Output) -> Vec<Value> {
    serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .flat_map(|report| {
            let report = report.unwrap_or_else(|error| {
                panic!(
                    "{error}: {}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
            });
            report["issues"].as_array().expect("an issue list").clone()
        })
        .collect()
}

fn primary_file(issue: &Value) -> Option<&str> {
    issue["annotations"]
        .as_array()?
        .iter()
        .find(|annotation| annotation["kind"] == "Primary")
        .and_then(|annotation| annotation["span"]["file_id"]["name"].as_str())
}

fn reports_the_duplicate_route_in(issues: &[Value], file: &str) -> bool {
    issues.iter().any(|issue| issue["code"] == "server-proof/duplicate-route" && primary_file(issue) == Some(file))
}

#[test]
fn a_named_check_reports_every_issue_of_its_file_that_the_whole_check_reports() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let directory = workspace(repository);

    let whole = issues(&analyze(directory.path(), &[]));
    let scoped_output = analyze_stdin(directory.path(), &["--stdin-input", "src/Second.php"], SECOND);
    let scoped = issues(&scoped_output);

    assert!(
        reports_the_duplicate_route_in(&scoped, "src/Second.php"),
        "the cross-file rule sees the file the check did not name: {scoped:#?}"
    );

    let mut whole = whole.iter().filter(|issue| primary_file(issue) == Some("src/Second.php")).collect::<Vec<_>>();
    let mut scoped = scoped.iter().collect::<Vec<_>>();
    whole.sort_by_key(|issue| issue.to_string());
    scoped.sort_by_key(|issue| issue.to_string());
    assert_eq!(scoped, whole, "the unnamed file's saved errors are none the text adds");
    assert!(!scoped_output.status.success(), "the duplicate route fails the check");
}

/// A project whose host checks it keeps the analysis the first check of a pending text makes, so the next one rechecks
/// only what the text changes, and neither prints the errors the saved files hold.
#[test]
fn a_pending_text_in_a_new_clone_keeps_the_analysis_of_a_project_with_checks_of_its_own() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = workspace(repository);
    let third = "<?php\n\nfunction third(): int { return 'text'; }\n";

    for check in ["first", "second"] {
        let found = issues(&analyze_stdin(directory.path(), &["--stdin-input", "src/Third.php"], third));

        let files: Vec<_> = found.iter().filter_map(primary_file).collect();
        assert!(!files.is_empty() && files.iter().all(|file| *file == "src/Third.php"), "{check}: {found:#?}");
        assert!(directory.path().join(".sharp/check/analysis").is_file(), "the {check} check keeps no analysis");
    }
}

#[test]
fn every_way_of_naming_a_file_checks_it_against_the_whole_project() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let directory = workspace(repository);
    for arguments in [&["init", "--quiet"][..], &["add", "src/Second.php"][..]] {
        assert!(
            process::status(Command::new("git").args(arguments).current_dir(directory.path())).expect("git").success()
        );
    }

    let pending = issues(&analyze_stdin(directory.path(), &["--stdin-input", "src/Second.php"], SECOND));
    assert!(reports_the_duplicate_route_in(&pending, "src/Second.php"), "--stdin-input: {pending:#?}");

    for (entry_point, issues) in [
        ("--staged", issues(&analyze(directory.path(), &["--staged"]))),
        ("--watch", first_watch_report(directory.path(), &["--watch"])),
    ] {
        assert!(reports_the_duplicate_route_in(&issues, "src/Second.php"), "{entry_point}: {issues:#?}");
        assert!(
            issues.iter().any(|issue| primary_file(issue) == Some("src/First.php")),
            "{entry_point} reports in the unnamed file too: {issues:#?}"
        );
    }
}

/// A project of one source file and the host `acme`, whose file is `host`, the PHP after its `<?php`.
fn host_workspace(host: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("temporary workspace");
    std::fs::create_dir_all(directory.path().join("src")).expect("src directory");
    std::fs::create_dir_all(directory.path().join("tools")).expect("tools directory");
    std::fs::write(
        directory.path().join("composer.json"),
        r#"{"autoload": {"classmap": ["src/"]}, "extra": {"sharp": {"extension-hosts": {"acme": {"file": "tools/host.php"}}}}}"#,
    )
    .expect("composer.json");
    std::fs::write(directory.path().join("src/Total.php"), "<?php\n\nfunction total(): int { return 1; }\n")
        .expect("the source file");
    std::fs::write(directory.path().join("tools/host.php"), format!("<?php\n\n{host}\n")).expect("the host's file");
    directory
}

/// What `sharp build` gives in `workspace` within `deadline`, which it fails to meet only when it hangs.
fn analyze_within(workspace: &Path, deadline: Duration) -> Output {
    let mut command = command(workspace, &[]);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(process::output(&mut command));
    });

    receiver
        .recv_timeout(deadline)
        .unwrap_or_else(|_| panic!("mago analyze ran past {} s", deadline.as_secs()))
        .expect("mago runs")
}

/// The host's file throws before it registers its worker, while a pool thread waits for the hosts to start, so the
/// analysis fails at once with an error naming the host and what it threw, and stops every interpreter without waiting
/// for that thread.
#[test]
fn a_host_that_throws_while_it_loads_fails_the_analysis_naming_the_host_and_its_error() {
    let workspace = host_workspace("throw new RuntimeException('the routes are missing');");

    let output = analyze_within(workspace.path(), Duration::from_secs(120));

    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("failed-extension-host"), "{printed}");
    assert!(
        printed.contains("The extension host `acme` failed: could not load: RuntimeException: the routes are missing"),
        "{printed}"
    );
}

/// The host's file logs to `STDERR`, as it did under a php process, and its log reaches mago's stderr.
#[test]
fn a_host_that_logs_to_stderr_while_it_loads_runs_and_its_log_reaches_mago_s_stderr() {
    let workspace = host_workspace(
        "fwrite(STDERR, \"acme loads its rules\\n\");\n(new Sharp\\Analysis\\Worker(new Sharp\\Analysis\\Extension('acme/rules', 'Rules', '1.0.0')))->run();",
    );

    let output = analyze_within(workspace.path(), Duration::from_secs(120));

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("acme loads its rules"), "{stderr}");
}

/// A project with an extension host, built: the route `/home` declared twice from before, an old error of the host in
/// `Second.php`, `/x` and `/y` once each, and `Third.php` asking the host whether the class `Gone` exists.
fn built_with_an_old_error(repository: &Path) -> tempfile::TempDir {
    let directory = workspace(repository);
    // The build keeps its analysis for a project with a PHP# file, as a project that checks a pending text has.
    let composer = directory.path().join("composer.json");
    let manifest = std::fs::read_to_string(&composer).expect("composer.json");
    let manifest = manifest.replace(r#""classmap":["src/"]"#, r#""classmap":["src/"],"psr-4":{"App\\":"app/"}"#);
    std::fs::write(&composer, manifest).expect("composer.json");
    std::fs::create_dir_all(directory.path().join("app")).expect("app directory");
    std::fs::write(directory.path().join("app/Price.sharp"), "namespace App;\n\nclass Price {\n}\n")
        .expect("PHP# file");
    std::fs::write(
        directory.path().join("app/Bad.sharp"),
        "namespace App;\n\nclass Bad {\n    public int wrong() {\n        return \"no\";\n    }\n}\n",
    )
    .expect("old error");
    std::fs::write(
        directory.path().join("src/Third.php"),
        "<?php\n\n// route: /x\n// finds: Gone\nfunction third(): int { return 1; }\n",
    )
    .expect("third file");
    std::fs::write(
        directory.path().join("src/Fourth.php"),
        "<?php\n\n// route: /y\nfunction fourth(): int { return 1; }\n",
    )
    .expect("fourth file");
    let saved = issues(&analyze(directory.path(), &[]));
    assert!(reports_the_duplicate_route_in(&saved, "src/Second.php"), "{saved:#?}");
    assert!(saved.iter().any(|issue| primary_file(issue) == Some("app/Bad.sharp")), "{saved:#?}");

    directory
}

#[test]
fn a_pending_text_prints_no_old_error_of_an_extension_in_another_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = built_with_an_old_error(repository);

    let checked = issues(&analyze_stdin(
        directory.path(),
        &["--stdin-input", "src/Third.php"],
        "<?php\n\n// route: /z\nfunction third(): int { return 1; }\n",
    ));

    for old in ["src/Second.php", "app/Bad.sharp"] {
        assert!(!checked.iter().any(|issue| primary_file(issue) == Some(old)), "{checked:#?}");
    }
}

#[test]
fn a_pending_text_prints_the_extension_error_it_adds_to_another_file() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);
    let directory = built_with_an_old_error(repository);

    let checked =
        issues(&analyze_stdin(directory.path(), &["--stdin-input", "src/Fourth.php"], "<?php\n\nclass Gone {}\n"));

    assert!(
        checked.iter().any(|issue| primary_file(issue) == Some("src/Third.php")
            && issue["message"].as_str().is_some_and(|message| message.ends_with("`Gone` is found."))),
        "the text changes what the host says of Third.php: {checked:#?}"
    );
}

#[test]
fn a_check_of_named_files_reports_their_errors_beside_a_host_that_does_not_load() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let directory = tempfile::tempdir().expect("temporary workspace");
    let mut new = Command::new(env!("CARGO_BIN_EXE_sharp"));
    new.args(["--no-version-check", "new", "web", "shop"]).current_dir(directory.path());
    assert!(process::status(&mut new).expect("sharp runs").success());
    let root = directory.path().join("shop");
    let manifest = std::fs::read_to_string(root.join("sharp.toml")).expect("sharp.toml");
    std::fs::write(root.join("sharp.toml"), format!("{manifest}\n[extension-hosts.shop]\nfile = \"tools/host.php\"\n"))
        .expect("sharp.toml");
    std::fs::create_dir_all(root.join("tools")).expect("tools directory");
    std::fs::write(root.join("tools/host.php"), "<?php\n\nthrow new RuntimeException('the routes are missing');\n")
        .expect("the host's file");
    let cart = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => \"one\";\n}\n";
    std::fs::create_dir_all(root.join("app/Shop")).expect("the Shop folder");
    std::fs::write(root.join("app/Shop/Cart.sharp"), cart).expect("the class");
    for arguments in [&["init", "--quiet"][..], &["add", "app/Shop/Cart.sharp"][..]] {
        assert!(process::status(Command::new("git").args(arguments).current_dir(&root)).expect("git").success());
    }

    for (entry_point, output) in [
        ("a path", analyze(&root, &["app/Shop/Cart.sharp"])),
        ("--staged", analyze(&root, &["--staged"])),
        ("--stdin-input", analyze_stdin(&root, &["--stdin-input", "app/Shop/Cart.sharp"], cart)),
    ] {
        assert_eq!(output.status.code(), Some(1), "{entry_point}: {}", String::from_utf8_lossy(&output.stderr));
        let codes: Vec<Value> = issues(&output).into_iter().map(|issue| issue["code"].clone()).collect();
        for code in ["invalid-return-statement", "failed-extension-host"] {
            assert!(codes.iter().any(|reported| reported == code), "{entry_point} lacks {code}: {codes:?}");
        }
    }
}
