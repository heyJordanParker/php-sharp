use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

const BEFORE: &str = include_str!("fixtures/fix/multipass.before.php");
const AFTER: &str = include_str!("fixtures/fix/multipass.after.php");

fn workspace(code: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("src")).unwrap();
    std::fs::write(directory.path().join("mago.toml"), include_str!("fixtures/fix/mago.toml")).unwrap();
    std::fs::write(directory.path().join("src/test.php"), code).unwrap();
    directory
}

fn run(workspace: &Path, command: &str, arguments: &[&str]) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "--threads", "2", command])
            .args(arguments)
            .env("MAGO_LOG", "info")
            .current_dir(workspace),
    )
    .unwrap()
}

fn contents(workspace: &Path) -> String {
    std::fs::read_to_string(workspace.join("src/test.php")).unwrap()
}

#[test]
fn fixes_dependent_rules_in_order_and_is_idempotent() {
    let directory = workspace(BEFORE);
    let output = run(directory.path(), "format", &[]);
    let log = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{log}");
    assert_eq!(contents(directory.path()), AFTER);
    let steps: Vec<_> = log.lines().filter(|line| line.contains("Running ")).collect();
    assert_eq!(steps.len(), 12, "{log}");
    for pass in steps.as_chunks::<4>().0 {
        for (line, tool) in pass.iter().zip(["guard", "analyze", "lint", "format"]) {
            assert!(line.contains(&format!("Running {tool}")), "{line}");
        }
    }

    let output = run(directory.path(), "format", &[]);
    assert!(output.status.success());
    assert_eq!(contents(directory.path()), AFTER);
    assert!(!String::from_utf8_lossy(&output.stderr).contains("fix pass 2"));
}

#[test]
fn applies_analyzer_fixes_before_formatting() {
    let directory = workspace(include_str!("fixtures/fix/analyzer.php"));
    let output = run(directory.path(), "format", &[]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(contents(directory.path()).contains("return $value;"));
    assert!(!contents(directory.path()).contains("=== true"));
}

#[test]
fn unfixable_issues_do_not_stop_other_fixes() {
    let directory = workspace(include_str!("fixtures/fix/unfixable.php"));
    let output = run(directory.path(), "format", &[]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(contents(directory.path()).contains("return $value === null;"));
    assert!(contents(directory.path()).contains("missing_function();"));
}

#[test]
fn reports_formatter_parse_failures() {
    let code = include_str!("fixtures/fix/invalid.php");
    let directory = workspace(code);
    let output = run(directory.path(), "format", &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(contents(directory.path()), code);
}

#[test]
fn respects_tool_exclusions() {
    let directory = workspace(BEFORE);
    std::fs::write(directory.path().join("mago.toml"), include_str!("fixtures/fix/exclusions.toml")).unwrap();
    for name in ["lint_excluded.php", "format_excluded.php", "source_excluded.php"] {
        std::fs::write(directory.path().join("src").join(name), BEFORE).unwrap();
    }

    let output = run(directory.path(), "format", &[]);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(contents(directory.path()), AFTER);
    assert_eq!(
        std::fs::read_to_string(directory.path().join("src/lint_excluded.php")).unwrap(),
        AFTER.replace("$value === null", "is_null($value)")
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("src/format_excluded.php")).unwrap(),
        BEFORE.replace("is_null($value)", "$value === null")
    );
    assert_eq!(std::fs::read_to_string(directory.path().join("src/source_excluded.php")).unwrap(), BEFORE);
}

