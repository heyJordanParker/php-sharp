//! Runs `sharp`, the command that replaces `mago`, on a project that mixes PHP# and PHP files.

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

const MISLAID: &str = "namespace Demo;\n\npublic class Report\n{\n      public int total() => 1;\n}\n";

const LAID: &str = "namespace Demo;\n\npublic class Report\n{\n    public int total() => 1;\n}\n";

fn workspace(report: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("src/Demo")).unwrap();
    std::fs::create_dir_all(directory.path().join("src/Lib")).unwrap();
    std::fs::write(
        directory.path().join("composer.json"),
        "{\"type\": \"library\", \"require\": {\"php\": \"^8.4\"}, \"autoload\": {\"classmap\": [\"src/\"]}}\n",
    )
    .unwrap();
    std::fs::write(directory.path().join("src/Lib/Calc.php"), include_str!("fixtures/sharp/Calc.php")).unwrap();
    std::fs::write(directory.path().join("src/Demo/Report.sharp"), report).unwrap();
    directory
}

fn run(workspace: &Path, command: &str, arguments: &[&str]) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--colors", "never", command])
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

    for kept in ["--staged", "--stdin-input", "--watch", "--reporting-format", "--fix"] {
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
    std::fs::write(
        root.join("composer.json"),
        "{\"type\": \"library\", \"require\": {\"php\": \"^8.4\"}, \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}, \"classmap\": [\"src/\"]}}\n",
    )
    .unwrap();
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

/// Every file under `root`, as its path from `root`, in order.
fn files_under(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                found.push(path.strip_prefix(root).unwrap().to_string_lossy().into_owned());
            }
        }
    }
    found.sort();

    found
}

#[test]
fn new_web_writes_the_web_project_in_the_one_shape() {
    let directory = tempfile::tempdir().unwrap();

    let output = run(directory.path(), "new", &["web", "shop"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let shop = directory.path().join("shop");
    assert_eq!(
        files_under(&shop),
        [
            ".dockerignore",
            ".env.example",
            ".gitignore",
            "Dockerfile",
            "app/Commands.sharp",
            "app/Home/HomePage.sharphtml",
            "app/Home/HomeRoute.sharp",
            "app/Home/HomeRoutes.sharp",
            "app/Module.sharp",
            "app/Web.sharp",
            "composer.json",
            "public/favicon.ico",
            "tests/Home/HomeTest.sharp",
            "tests/PHPUnit.sharp",
            "tests/phpunit.xml",
        ]
    );
    let composer = std::fs::read_to_string(shop.join("composer.json")).unwrap();
    assert!(composer.contains("\"name\": \"app/shop\""), "{composer}");
    assert!(!composer.contains("{{"), "{composer}");
}

#[test]
fn new_console_writes_the_console_project_in_the_one_shape() {
    let directory = tempfile::tempdir().unwrap();

    let output = run(directory.path(), "new", &["console", "tool"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let files = files_under(&directory.path().join("tool"));
    assert!(files.contains(&"app/Commands.sharp".to_owned()), "{files:?}");
    assert!(files.contains(&"tests/CommandsTest.sharp".to_owned()), "{files:?}");
    assert!(!files.iter().any(|file| file.starts_with("public/")), "{files:?}");
}

#[test]
fn new_web_in_a_folder_that_holds_the_name_exits_1_and_writes_nothing() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(directory.path().join("shop")).unwrap();
    std::fs::write(directory.path().join("shop/keep.txt"), "mine").unwrap();

    let output = run(directory.path(), "new", &["web", "shop"]);

    assert_eq!(output.status.code(), Some(1), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stderr).contains("error: shop already exists."));
    assert_eq!(files_under(&directory.path().join("shop")), ["keep.txt"]);
}

#[test]
fn migrations_add_writes_an_empty_migration_named_by_its_time() {
    let directory = tempfile::tempdir().unwrap();

    let output = run(directory.path(), "migrations", &["add", "CreateUsers"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let files = files_under(&directory.path().join("app/Migrations"));
    assert_eq!(files.len(), 1, "{files:?}");
    let name = files[0].strip_suffix(".sharp").unwrap();
    let stamp = name.strip_prefix('M').and_then(|rest| rest.strip_suffix("_CreateUsers")).unwrap();
    assert!(stamp.len() == 14 && stamp.chars().all(|digit| digit.is_ascii_digit()), "{name}");
    let source = std::fs::read_to_string(directory.path().join("app/Migrations").join(&files[0])).unwrap();
    assert!(source.contains(&format!("public class {name} : Migration")), "{source}");
    assert!(source.contains(&format!("public override string id => \"{name}\";")), "{source}");
}

/// A project that still holds a `mago.toml`, its one setting `toml`: `sharp build` reads no `mago.toml`, so it exits 1
/// and names where the setting moved, or that every rule runs for a rule setting.
fn build_with_mago_toml(toml: &str) -> (Option<i32>, String) {
    let directory = lint_workspace("file_get_contents($f)");
    std::fs::write(directory.path().join("mago.toml"), toml).unwrap();

    let output = run(directory.path(), "build", &[]);

    (output.status.code(), format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
}

#[test]
fn build_refuses_a_mago_toml_naming_where_its_setting_moved() {
    for (toml, line) in [
        ("[server]\nlisten = \"127.0.0.1:9000\"\n", "Move [server] to composer.json's extra.sharp.server."),
        ("[source]\npaths = [\"src\"]\n", "Move source to composer.json's autoload.psr-4."),
        ("[linter]\nexcludes = [\"src\"]\n", "Move excludes to composer.json's autoload.exclude-from-classmap."),
        ("[formatter]\nprint-width = 80\n", "PHP# has no formatter setting: every rule runs."),
        ("version = \"0.13\"\n", "PHP# reads the project's pin from composer.lock's heyjordanparker/php-sharp-composer."),
        ("threads = 4\n", "Set threads with --threads or MAGO_THREADS."),
        ("no-version-check = true\n", "PHP# has no no-version-check setting: the pin check always runs."),
    ] {
        let (code, printed) = build_with_mago_toml(toml);
        let line = format!("error: mago.toml is no longer read. {line}");

        assert_eq!(code, Some(1), "{toml}: {printed}");
        assert!(printed.contains(&line), "{toml}: {printed}");
        assert!(printed.trim_end().ends_with("Run sharp build --fix to move it."), "{toml}: {printed}");
    }
}

/// The project's sources are `composer.json`'s: each `autoload` and `autoload-dev` folder and file, less
/// `autoload.exclude-from-classmap`, with no `mago.toml`.
#[test]
fn build_reads_the_sources_composer_json_autoloads() {
    let directory = lint_workspace("@file_get_contents($f)");
    let manifest = |exclude: &str| {
        format!(
            "{{\"type\": \"library\", \"require\": {{\"php\": \"^8.4\"}}, \"autoload\": {{\"psr-4\": {{\"App\\\\\": \"app/\"}}, \
             \"classmap\": [\"src/\"], \"exclude-from-classmap\": [{exclude}]}}}}\n"
        )
    };
    std::fs::write(directory.path().join("composer.json"), manifest("")).unwrap();

    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(1), "{printed}");
    assert!(printed.contains("src/b.php") && printed.contains("no-error-control-operator"), "{printed}");

    std::fs::write(directory.path().join("composer.json"), manifest("\"src/b.php\"")).unwrap();
    let output = run(directory.path(), "build", &["--reporting-format", "emacs"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(!printed.contains("no-error-control-operator"), "{printed}");
}

/// `sharp build --fix` moves a project's `mago.toml` into its `composer.json` once, and deletes it: the sources go to
/// `autoload`, `[server]` and `extension-hosts` to `extra.sharp`, and a rule setting, which has no place there, is
/// dropped with a line naming it.
#[test]
fn build_fix_moves_mago_toml_into_composer_json_and_deletes_it() {
    let directory = lint_workspace("file_get_contents($f)");
    std::fs::write(directory.path().join("composer.json"), "{\"type\": \"library\"}\n").unwrap();
    std::fs::write(
        directory.path().join("mago.toml"),
        "php-version = \"8.4\"\n\n[source]\npaths = [\"app\", \"src\"]\nexcludes = [\"src/Legacy\"]\n\n\
         [server]\nlisten = \"127.0.0.1:9000\"\n\n[extension-hosts.acme]\nenabled = false\n\n[analyzer]\nfind-unused-definitions = true\n",
    )
    .unwrap();

    let output = run(directory.path(), "build", &["--fix"]);
    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.path().join("composer.json")).unwrap()).unwrap();

    assert!(!directory.path().join("mago.toml").exists(), "{printed}");
    assert_eq!(manifest["type"], "library", "{manifest}");
    assert_eq!(manifest["require"]["php"], "^8.4", "{manifest}");
    assert_eq!(manifest["autoload"]["classmap"], serde_json::json!(["app/", "src/"]), "{manifest}");
    assert_eq!(manifest["autoload"]["exclude-from-classmap"], serde_json::json!(["src/Legacy"]), "{manifest}");
    assert_eq!(manifest["extra"]["sharp"]["server"], serde_json::json!({"listen": "127.0.0.1:9000"}), "{manifest}");
    assert_eq!(manifest["extra"]["sharp"]["extension-hosts"], serde_json::json!({"acme": {"enabled": false}}));
    assert!(printed.contains("Dropped analyzer from mago.toml. PHP# has no analyzer setting: every rule runs."), "{printed}");
}
