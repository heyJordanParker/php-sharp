//! Runs `sharp`, the command that replaces `mago`, on a project that mixes PHP# and PHP files.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

const LIBRARY: &str = "{\"type\": \"library\"}\n";

const MISLAID: &str = "namespace Demo;\n\npublic class Report\n{\n      public int total() => 1;\n}\n";

const LAID: &str = "namespace Demo;\n\npublic class Report\n{\n    public int total() => 1;\n}\n";

fn workspace(report: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("src/Demo")).unwrap();
    std::fs::create_dir_all(directory.path().join("src/Lib")).unwrap();
    std::fs::write(directory.path().join("mago.toml"), include_str!("fixtures/sharp/mago.toml")).unwrap();
    std::fs::write(directory.path().join("composer.json"), LIBRARY).unwrap();
    std::fs::write(directory.path().join("src/Lib/Calc.php"), include_str!("fixtures/sharp/Calc.php")).unwrap();
    std::fs::write(directory.path().join("src/Demo/Report.sharp"), report).unwrap();
    directory
}

fn run(workspace: &Path, command: &str, arguments: &[&str]) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", command])
            .args(arguments)
            .env("MAGO_LOG", "info")
            .current_dir(workspace),
    )
    .unwrap()
}

fn report(workspace: &Path) -> String {
    std::fs::read_to_string(workspace.join("src/Demo/Report.sharp")).unwrap()
}

#[test]
fn format_writes_a_sharp_file_in_the_one_style() {
    let directory = workspace(MISLAID);

    let output = run(directory.path(), "format", &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "fmt: {stderr}");
    assert_eq!(report(directory.path()), LAID);
}

#[test]
fn format_check_fails_on_a_sharp_file_not_in_the_one_style_and_passes_on_one_in_it() {
    let directory = workspace(MISLAID);

    let output = run(directory.path(), "format", &["--verify-no-changes"]);

    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("error: src/Demo/Report.sharp would change: run sharp format."),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report(directory.path()), MISLAID, "format --verify-no-changes changed the file");

    let directory = workspace(LAID);
    let output = run(directory.path(), "format", &["--verify-no-changes"]);

    assert!(output.status.success(), "format --verify-no-changes failed: {}", String::from_utf8_lossy(&output.stderr));
}

/// The flags `sharp build --help` and `sharp format --help` list, as a user sees them.
fn flags_of(command: &str) -> Vec<String> {
    let directory = tempfile::tempdir().unwrap();
    let output = run(directory.path(), command, &["--help"]);
    let help = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut flags: Vec<String> = help
        .split(|c: char| c.is_whitespace() || c == ',' || c == '=' || c == '<')
        .filter(|word| word.starts_with("--") && word.len() > 2)
        .map(str::to_owned)
        .collect();
    flags.sort();
    flags.dedup();
    flags
}

#[test]
fn build_lists_only_the_flags_a_user_needs() {
    let flags = flags_of("build");

    for kept in ["--staged", "--stdin-input", "--watch", "--reporting-format"] {
        assert!(flags.iter().any(|flag| flag == kept), "{kept} is missing: {flags:?}");
    }
    for deleted in [
        "--scan-only",
        "--only",
        "--no-stubs",
        "--skip-ignores",
        "--list-codes",
        "--substitute",
        "--baseline",
        "--generate-baseline",
        "--semantics",
        "--pedantic",
        "--stats",
        "--fix",
    ] {
        assert!(!flags.iter().any(|flag| flag == deleted), "{deleted} is listed: {flags:?}");
    }
}

#[test]
fn format_lists_only_the_flags_a_user_needs() {
    let flags = flags_of("format");

    for kept in ["--verify-no-changes", "--stdin-input", "--staged"] {
        assert!(flags.iter().any(|flag| flag == kept), "{kept} is missing: {flags:?}");
    }
    for deleted in [
        "--check",
        "--dry-run",
        "--no-guard",
        "--no-analyze",
        "--no-lint",
        "--no-fmt",
        "--max-passes",
        "--potentially-unsafe",
        "--ignore-baseline",
        "--fail-on-remaining",
    ] {
        assert!(!flags.iter().any(|flag| flag == deleted), "{deleted} is listed: {flags:?}");
    }
}

/// A project whose PHP# file is clean and whose PHP file calls `file_get_contents` with `@`, which is the one
/// `no-error-control-operator` error.
fn lint_workspace(call: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("mago.toml"), "php-version = \"8.4\"\n\n[source]\npaths = [\"app\", \"src\"]\n").unwrap();
    std::fs::write(root.join("composer.json"), LIBRARY).unwrap();
    std::fs::write(
        root.join("app/A.sharp"),
        "namespace App;\n\npublic class A\n{\n    public static int one() => 1;\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/b.php"),
        format!(
            "<?php\n\ndeclare(strict_types=1);\n\nfunction read(string $f): string|false\n{{\n    return {call};\n}}\n"
        ),
    )
    .unwrap();
    directory
}

#[test]
fn build_lints_the_php_files_beside_a_sharp_file() {
    let directory = lint_workspace("@file_get_contents($f)");

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("src/b.php") && printed.contains("no-error-control-operator"), "{printed}");
    assert!(!printed.contains("does not support PHP# files"), "{printed}");
}

/// A build reads the project once, into the analysis, so a file only `analyzer.excludes` names is in no check's files.
#[test]
fn build_lints_no_file_that_only_the_analyzer_excludes() {
    let directory = lint_workspace("@file_get_contents($f)");
    std::fs::write(
        directory.path().join("mago.toml"),
        "php-version = \"8.4\"\n\n[source]\npaths = [\"app\", \"src\"]\n\n[analyzer]\nexcludes = [\"src/b.php\"]\n",
    )
    .unwrap();

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(!printed.contains("no-error-control-operator"), "{printed}");
}

#[test]
fn build_lints_no_file_that_the_linter_excludes() {
    let directory = lint_workspace("@file_get_contents($f)");
    std::fs::write(
        directory.path().join("mago.toml"),
        "php-version = \"8.4\"\n\n[source]\npaths = [\"app\", \"src\"]\n\n[linter]\nexcludes = [\"src/b.php\"]\n",
    )
    .unwrap();

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(!printed.contains("no-error-control-operator"), "{printed}");
}

#[test]
fn build_runs_no_integration_rule_on_a_project_that_names_none() {
    let directory = lint_workspace("file_get_contents($f)");

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));

    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(!printed.contains("psl-") && !printed.contains("use-wp-functions"), "{printed}");
}

#[test]
fn build_says_nothing_of_guard_rules_on_a_project_that_names_none() {
    let directory = workspace(LAID);

    let output = run(directory.path(), "build", &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success(), "build: {stderr}");
    assert!(!stderr.to_lowercase().contains("guard"), "build named the guard: {stderr}");
}
