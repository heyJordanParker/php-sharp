//! Integration tests for `sharp build --stdin-input`.
//!
//! These tests run `sharp build` with content piped via stdin and a path argument
//! and verify that the path is used for reporting.

use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use mago_database::process;

/// Strip leading log lines (e.g. " INFO ...") so the remainder is JSON.
fn strip_log_prefix(stdout: &str) -> &str {
    let s = stdout.trim();
    let start = s.find('{').unwrap_or(0);
    s[start..].trim()
}

/// Minimal JSON parsing to read the "issues" array and file "name" from the first issue.
/// Returns None if stdout is empty or not valid JSON (e.g. when no issues and report is empty).
fn parse_issues_json(stdout: &str) -> Option<(usize, Vec<String>)> {
    let s = strip_log_prefix(stdout);
    if s.is_empty() {
        return Some((0, vec![]));
    }
    let json: serde_json::Value = serde_json::from_str(s).ok()?;
    let issues = json.get("issues")?.as_array()?;
    let names: Vec<String> = issues
        .iter()
        .filter_map(|issue| {
            let ann = issue.get("annotations")?.as_array()?.first()?;
            let span = ann.get("span")?;
            let file_id = span.get("file_id")?;
            file_id.get("name").and_then(|n| n.as_str()).map(String::from)
        })
        .collect();

    Some((issues.len(), names))
}

/// The `sharp` this test's own build produced, so another build's binary, or one on the PATH, never stands in for it.
fn sharp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_sharp"))
}

/// Returns true if the sharp binary can actually execute on this host.
/// This is false when cross-compiling (e.g., building aarch64 on x86_64).
fn can_run_sharp() -> bool {
    process::status(Command::new(sharp_bin()).arg("--help").stdout(Stdio::null()).stderr(Stdio::null()))
        .is_ok_and(|s| s.success())
}

fn run_sharp_stdin(workspace: &Path, path_arg: &str, stdin_content: &str) -> (std::process::Output, String) {
    let args =
        ["--workspace", workspace.to_str().unwrap(), "build", "--stdin-input", path_arg, "--reporting-format", "json"];

    let mut child = process::spawn(
        Command::new(sharp_bin()).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()),
    )
    .expect("failed to spawn sharp");

    child.stdin.as_mut().unwrap().write_all(stdin_content.as_bytes()).unwrap();
    let output = child.wait_with_output().expect("failed to run sharp");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();

    (output, stdout)
}

#[test]
fn test_lint_stdin_input_uses_path_in_output() {
    if !can_run_sharp() {
        return;
    }

    let temp_dir = tempfile::tempdir().unwrap();
    let workspace = temp_dir.path();

    std::fs::create_dir(workspace.join("src")).unwrap();
    std::fs::write(workspace.join("composer.json"), r#"{"autoload": {"classmap": ["src/"]}}"#).unwrap();
    std::fs::write(workspace.join("src").join("example.php"), "<?php\n").unwrap();

    // PHP that triggers at least one lint issue, so the report contains the file path.
    let php = r#"<?php
  $x=1;
"#;
    let (_output, stdout) = run_sharp_stdin(workspace, "src/example.php", php);

    assert!(
        stdout.contains("example.php"),
        "build --stdin-input output should contain the file path in report; got: {}",
        stdout
    );
}

/// When the path argument has a leading "./", the reported file name in JSON must be normalized
/// (no "./"), as for disk-loaded files.
#[test]
fn test_analyze_stdin_input_normalizes_dot_slash_path() {
    if !can_run_sharp() {
        return;
    }

    let temp_dir = tempfile::tempdir().unwrap();
    let workspace = temp_dir.path();

    std::fs::create_dir(workspace.join("src")).unwrap();
    std::fs::write(workspace.join("composer.json"), r#"{"autoload": {"classmap": ["src/"]}}"#).unwrap();
    std::fs::write(workspace.join("src").join("example.php"), "<?php\n").unwrap();

    let php = r#"<?php
function f(): int { return "not an int"; }
"#;
    // Pass path with leading ./ so we verify it is normalized in the report.
    let (_output, stdout) = run_sharp_stdin(workspace, "./src/example.php", php);

    let (count, names) = parse_issues_json(&stdout).expect("output should be valid JSON with issues");
    assert!(count >= 1, "expected at least one issue; got: {}", stdout);
    for name in &names {
        assert!(!name.starts_with("./"), "reported file name must be normalized (no leading ./); got name: {:?}", name);
        assert!(
            name == "src/example.php" || name.ends_with("example.php"),
            "reported file name should be workspace-relative; got: {:?}",
            name
        );
    }
}

/// An unsaved edit that breaks a file reading the edited one fails the check, as the compile refuses it: the reader's
/// error is reported in the reader.
#[test]
fn stdin_input_reports_the_error_its_content_causes_in_a_reader() {
    if !can_run_sharp() {
        return;
    }

    let temp_dir = tempfile::tempdir().unwrap();
    let workspace = temp_dir.path();

    std::fs::create_dir_all(workspace.join("src/Alpha")).unwrap();
    std::fs::create_dir_all(workspace.join("src/Beta")).unwrap();
    std::fs::write(
        workspace.join("composer.json"),
        r#"{"type": "library", "require": {"php": "^8.5"}, "autoload": {"classmap": ["src/"]}}"#,
    )
    .unwrap();
    std::fs::write(
        workspace.join("src/Alpha/First.sharp"),
        "namespace Repro.Alpha;\n\nimport Repro.Beta.Second;\n\npublic final class First\n{\n    public string name() => new Second().name();\n}\n",
    )
    .unwrap();
    std::fs::write(
        workspace.join("src/Beta/Second.sharp"),
        "namespace Repro.Beta;\n\npublic final class Second\n{\n    public string name() => \"second\";\n}\n",
    )
    .unwrap();

    let compiled = process::output(Command::new(sharp_bin()).args([
        "--workspace",
        workspace.to_str().unwrap(),
        "--no-version-check",
        "build",
    ]))
    .unwrap();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));

    let without_name = "namespace Repro.Beta;\n\npublic final class Second\n{\n}\n";
    let (output, stdout) = run_sharp_stdin(workspace, "src/Beta/Second.sharp", without_name);

    let (_, files) = parse_issues_json(&stdout).expect("a JSON report");
    assert!(
        stdout.contains("non-existent-method") && files.iter().any(|file| file == "src/Alpha/First.sharp"),
        "the reader's error is reported in the reader: {stdout}"
    );
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
}

/// The newest generation ref of the `.sharp` folder of the project at `workspace`, by its name.
fn newest_generation(workspace: &Path) -> String {
    std::fs::read_dir(workspace.join(".sharp/generations"))
        .unwrap()
        .filter_map(|entry| entry.unwrap().file_name().to_str()?.parse::<u64>().ok())
        .max()
        .unwrap()
        .to_string()
}

/// A check of unsaved content keeps nothing of it: the compile after it has nothing to do, and the `.sharp` folder keeps
/// the generation the last compile published.
#[test]
fn a_stdin_check_writes_nothing_of_its_content() {
    if !can_run_sharp() {
        return;
    }

    let temp_dir = tempfile::tempdir().unwrap();
    let workspace = temp_dir.path();

    std::fs::create_dir_all(workspace.join("src/Alpha")).unwrap();
    std::fs::create_dir_all(workspace.join("src/Beta")).unwrap();
    std::fs::write(
        workspace.join("composer.json"),
        r#"{"type": "library", "require": {"php": "^8.5"}, "autoload": {"classmap": ["src/"]}}"#,
    )
    .unwrap();
    std::fs::write(
        workspace.join("src/Alpha/First.sharp"),
        "namespace Repro.Alpha;\n\nimport Repro.Beta.Second;\n\npublic final class First\n{\n    public string name() => new Second().name();\n}\n",
    )
    .unwrap();
    std::fs::write(
        workspace.join("src/Beta/Second.sharp"),
        "namespace Repro.Beta;\n\npublic final class Second\n{\n    public string name() => \"second\";\n}\n",
    )
    .unwrap();
    let compile = || {
        process::output(Command::new(sharp_bin()).args([
            "--workspace",
            workspace.to_str().unwrap(),
            "--no-version-check",
            "build",
        ]))
        .unwrap()
    };

    let compiled = compile();
    assert!(compiled.status.success(), "{}", String::from_utf8_lossy(&compiled.stderr));
    let before = newest_generation(workspace);

    let without_name = "namespace Repro.Beta;\n\npublic final class Second\n{\n}\n";
    let (output, _) = run_sharp_stdin(workspace, "src/Beta/Second.sharp", without_name);
    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));

    let again = compile();
    assert!(again.status.success(), "{}", String::from_utf8_lossy(&again.stderr));
    assert_eq!(newest_generation(workspace), before, "the check published a generation");
}

/// A PHP# project of one wrong type no write touches, a price, and a cart that reads the price, already built.
fn built_shop() -> tempfile::TempDir {
    let shop = unbuilt_shop();
    process::output(Command::new(sharp_bin()).arg("--workspace").arg(shop.path()).arg("build")).expect("sharp builds");

    shop
}

/// The project of [`built_shop`], as a new clone holds it, with no build run in it.
fn unbuilt_shop() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("app")).unwrap();
    std::fs::write(
        root.join("composer.json"),
        r#"{"type": "project", "require": {"php": "^8.4"}, "autoload": {"psr-4": {"App\\": "app/"}}}"#,
    )
    .unwrap();
    let files = [
        ("app/Price.sharp", "namespace App;\n\npublic class Price\n{\n    public int total() => 1;\n}\n"),
        (
            "app/Cart.sharp",
            "namespace App;\n\npublic class Cart\n{\n    public int sum(Price price) => price.total();\n}\n",
        ),
        ("app/Bad.sharp", "namespace App;\n\npublic class Bad\n{\n    public int one() => \"one\";\n}\n"),
    ];
    for (name, contents) in files {
        std::fs::write(root.join(name), contents).unwrap();
    }

    directory
}

/// The check of a pending text prints each error of that file, and of another file only what the text adds.
#[test]
fn a_pending_text_prints_the_errors_it_adds_to_other_files() {
    if !can_run_sharp() {
        return;
    }
    let shop = built_shop();

    let renamed = "namespace App;\n\npublic class Price\n{\n    public int amount() => 1;\n}\n";
    let (_, stdout) = run_sharp_stdin(shop.path(), "app/Price.sharp", renamed);

    assert!(stdout.contains("non-existent-method") && stdout.contains("Cart.sharp"), "{stdout}");
    assert!(!stdout.contains("Bad.sharp"), "{stdout}");
}

/// The first check in a project no build ran in prints what a check after a build prints, and so does the next one.
#[test]
fn a_pending_text_in_a_new_clone_prints_only_the_errors_it_adds_to_other_files() {
    if !can_run_sharp() {
        return;
    }
    let shop = unbuilt_shop();
    let renamed = "namespace App;\n\npublic class Price\n{\n    public int amount() => 1;\n}\n";

    for check in ["first", "second"] {
        let (_, stdout) = run_sharp_stdin(shop.path(), "app/Price.sharp", renamed);

        assert!(stdout.contains("non-existent-method") && stdout.contains("Cart.sharp"), "{check}: {stdout}");
        assert!(!stdout.contains("Bad.sharp"), "{check}: {stdout}");
    }
    let late = "namespace App;\n\npublic class Late\n{\n    public int one() => \"one\";\n}\n";
    std::fs::write(shop.path().join("app/Late.sharp"), late).unwrap();

    let (_, stdout) = run_sharp_stdin(shop.path(), "app/Price.sharp", renamed);

    assert!(!stdout.contains("Late.sharp"), "a saved error isn't one the text adds: {stdout}");
}

/// A file that is not saved yet prints what it prints once it is saved.
#[test]
fn a_pending_new_file_prints_what_it_prints_once_saved() {
    if !can_run_sharp() {
        return;
    }
    let shop = built_shop();
    // A build that refuses a file prints its errors alone, so the saved side needs a project with none.
    std::fs::remove_file(shop.path().join("app/Bad.sharp")).unwrap();
    process::output(Command::new(sharp_bin()).arg("--workspace").arg(shop.path()).arg("build")).expect("sharp builds");
    let fresh = "namespace App;\n\npublic class Fresh\n{\n    public int one() => 1;\n}\n";
    let in_fresh = |stdout: &str| {
        let (_, names) = parse_issues_json(stdout).expect("a JSON report");
        names.iter().filter(|name| name.ends_with("Fresh.sharp")).count()
    };

    let (_, pending) = run_sharp_stdin(shop.path(), "app/Fresh.sharp", fresh);
    std::fs::write(shop.path().join("app/Fresh.sharp"), fresh).unwrap();
    let saved = process::output(Command::new(sharp_bin()).arg("--workspace").arg(shop.path()).args([
        "build",
        "--reporting-format",
        "json",
    ]))
    .expect("sharp builds");
    let saved = String::from_utf8_lossy(&saved.stdout);

    assert_ne!(in_fresh(&saved), 0, "{saved}");
    assert_eq!(in_fresh(&pending), in_fresh(&saved), "{pending}\n{saved}");
}
