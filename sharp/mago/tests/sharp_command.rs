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

#[test]
fn format_check_of_named_paths_checks_those_files_alone() {
    let directory = workspace(LAID);
    std::fs::write(directory.path().join("src/Demo/Mislaid.sharp"), MISLAID.replace("Report", "Mislaid")).unwrap();

    let named = run(directory.path(), "format", &["--verify-no-changes", "src/Demo/Report.sharp"]);
    let whole = run(directory.path(), "format", &["--verify-no-changes"]);

    assert!(named.status.success(), "{}", String::from_utf8_lossy(&named.stderr));
    assert_eq!(whole.status.code(), Some(1), "{}", String::from_utf8_lossy(&whole.stderr));
    let stderr = String::from_utf8_lossy(&whole.stderr);
    assert!(stderr.contains("error: src/Demo/Mislaid.sharp would change: run sharp format."), "{stderr}");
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
fn a_command_in_a_folder_of_a_project_prints_each_path_as_it_was_typed() {
    let directory = tempfile::tempdir().unwrap();
    let app = directory.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(directory.path().join("sharp.toml"), "[workspace]\nname = \"app/shop\"\nnamespace = \"App\"\n")
        .unwrap();
    std::fs::write(app.join("Module.sharp"), "namespace App;\n\nmodule\n{}\n").unwrap();

    let outlined = run(&app, "debug", &["outline", "--json", "Module.sharp"]);
    let effects = run(&app, "debug", &["effects", "missing.json"]);

    let printed = String::from_utf8_lossy(&outlined.stdout);
    assert!(outlined.status.success(), "{}", String::from_utf8_lossy(&outlined.stderr));
    assert!(printed.contains("\"path\":\"Module.sharp\""), "{printed}");
    let refused = String::from_utf8_lossy(&effects.stderr);
    assert!(refused.contains("`missing.json`"), "{refused}");
    assert!(!refused.contains("Overriding workspace"), "{refused}");
}

#[test]
fn only_a_workspace_the_person_names_is_reported() {
    let directory = tempfile::tempdir().unwrap();
    let member = directory.path().join("api");
    std::fs::create_dir_all(member.join("app")).unwrap();
    std::fs::write(directory.path().join("sharp.toml"), "[workspace]\nname = \"app/shop\"\nmembers = [\"api\"]\n")
        .unwrap();
    std::fs::write(member.join("sharp.toml"), "[workspace]\nname = \"app/api\"\nnamespace = \"App\"\nroot = \"..\"\n")
        .unwrap();
    std::fs::write(member.join("app/Module.sharp"), "namespace App;\n\nmodule\n{}\n").unwrap();

    let every_member = run(directory.path(), "format", &[]);
    let named = run(directory.path(), "--workspace", &["api", "format"]);

    let stderr = String::from_utf8_lossy(&every_member.stderr);
    assert!(every_member.status.success(), "{stderr}");
    assert!(!stderr.contains("Overriding workspace"), "{stderr}");
    let stderr = String::from_utf8_lossy(&named.stderr);
    assert!(stderr.contains("Overriding workspace directory with api."), "{stderr}");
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
            ".env.example",
            ".gitignore",
            "app/Commands.sharp",
            "app/Home/HomePage.sharphtml",
            "app/Home/HomeRoute.sharp",
            "app/Home/HomeRoutes.sharp",
            "app/Module.sharp",
            "app/Web.sharp",
            "public/favicon.ico",
            "sharp.toml",
            "tests/Home/HomeTests.sharp",
        ]
    );
    let sharp_toml = std::fs::read_to_string(shop.join("sharp.toml")).unwrap();
    assert!(sharp_toml.contains("name = \"app/shop\""), "{sharp_toml}");
    assert!(!sharp_toml.contains("{{"), "{sharp_toml}");
    assert!(sharp_toml.ends_with("[dependencies]\n"), "{sharp_toml}");
}

/// `sharp init` moves a `composer.json` project to a `sharp.toml` once: packages at `composer.lock`'s versions, a folder
/// outside app/ and tests/ as a package, and Composer's files deleted.
#[test]
fn init_moves_a_composer_json_project_to_a_sharp_toml() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "composer.json",
        r#"{"name": "acme/shop", "type": "project", "require": {"php": "^8.4", "psr/log": "^3.0"},
        "autoload": {"psr-4": {"Acme\\Shop\\": "app/", "Database\\": "database/"}, "classmap": ["bootstrap/"]},
        "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
    );
    write(
        "composer.lock",
        r#"{"packages": [{"name": "psr/log", "version": "3.0.1"},
        {"name": "heyjordanparker/php-sharp-composer", "version": "0.1.0"}], "packages-dev": []}"#,
    );
    write("database/Seeder.php", "<?php\nnamespace Database;\nclass Seeder {}\n");
    write("bootstrap/app.php", "<?php\nreturn 1;\n");
    write("vendor/psr/log/composer.json", "{}");

    let output = run(root, "init", &[]);

    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(printed.starts_with("Moved composer.json to sharp.toml: 1 package, 1 folder."), "{printed}");
    assert!(printed.contains("`bootstrap` is left out: it holds no class"), "{printed}");
    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();
    let sharp_toml = read("sharp.toml");
    assert!(sharp_toml.contains("namespace = \"Acme.Shop\""), "{sharp_toml}");
    assert!(sharp_toml.contains("\"psr/log\" = \"^3.0\""), "{sharp_toml}");
    assert!(read("database/composer.json").contains("acme/shop-database"));
    assert!(read("sharp.lock").contains("3.0.1"));
    assert!(sharp_toml.contains("requires-sharp = "), "{sharp_toml}");
    for gone in ["composer.json", "composer.lock", "vendor"] {
        assert!(!root.join(gone).exists(), "{gone}");
    }
    let again = run(root, "init", &[]);
    assert_eq!(again.status.code(), Some(1), "{}", String::from_utf8_lossy(&again.stderr));
}

#[test]
fn new_console_writes_the_console_project_in_the_one_shape() {
    let directory = tempfile::tempdir().unwrap();

    let output = run(directory.path(), "new", &["console", "tool"]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let files = files_under(&directory.path().join("tool"));
    assert!(files.contains(&"app/Commands.sharp".to_owned()), "{files:?}");
    assert!(files.contains(&"tests/CommandsTests.sharp".to_owned()), "{files:?}");
    assert!(!files.contains(&"composer.json".to_owned()), "{files:?}");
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

/// `sharp test --no-run` compiles what `sharp test` compiles, the `autoload` and `autoload-dev` folders, and runs
/// nothing, as `cargo test --no-run` does: an app that imports a class of `autoload-dev` builds, with no PHPUnit and no
/// install.
#[test]
fn test_no_run_compiles_the_tests_folders_and_runs_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let files = [
        (
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}, "autoload-dev": {"psr-4": {"Support\\": "support/"}}}"#,
        ),
        (
            "support/Fixed.php",
            "<?php\n\nnamespace Support;\n\nfinal class Fixed\n{\n    public static function two(): int\n    {\n        return 2;\n    }\n}\n",
        ),
        (
            "app/Commands.sharp",
            "namespace App;\n\nimport Sharp.System.ExitCode;\nimport Support.Fixed;\n\nextern Fixed uses none;\n\npublic class Commands\n{\n    public ExitCode main() => new ExitCode(Fixed.two());\n}\n",
        ),
    ];
    for (name, contents) in files {
        std::fs::create_dir_all(root.join(name).parent().unwrap()).unwrap();
        std::fs::write(root.join(name), contents).unwrap();
    }

    let output = run(root, "test", &["--no-run"]);

    let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{printed}");
    assert!(!printed.contains("PHPUnit"), "{printed}");
    assert!(!root.join("vendor").exists(), "{printed}");
}

/// A new project's `[dependencies]` lists nothing, and no restore has written a sharp.lock yet.
#[test]
fn list_package_of_a_project_that_lists_nothing_says_so() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(
        root.join("sharp.toml"),
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n[dependencies]\n",
    )
    .unwrap();

    for flags in [&["package"][..], &["package", "--outdated"], &["package", "--vulnerable"]] {
        let output = run(root, "list", flags);

        let printed = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert_eq!(output.status.code(), Some(0), "{flags:?}: {printed}");
        assert!(printed.contains("sharp.toml has no packages."), "{flags:?}: {printed}");
    }
}

/// A `sharp.toml` project whose `[workspace]` asks for the PHP# release `requires`.
fn pinned(requires: &str) -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    std::fs::create_dir(directory.path().join("app")).unwrap();
    std::fs::write(
        directory.path().join("sharp.toml"),
        format!("[workspace]\nname = \"demo/pinned\"\nnamespace = \"Demo\"\nrequires-sharp = \"{requires}\"\n"),
    )
    .unwrap();
    directory
}

#[test]
fn a_project_that_requires_another_release_is_refused() {
    let directory = pinned("0.0.1");

    let output = run(directory.path(), "build", &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let release = env!("MAGO_RELEASE");
    let refusal = format!("error: this project pins PHP# 0.0.1, and this sharp is {release}. Install sharp 0.0.1.");
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(&refusal), "{stderr}");
}

#[test]
fn a_project_whose_range_holds_this_release_is_taken() {
    let directory = pinned(&format!(">={}", env!("MAGO_RELEASE")));

    let output = run(directory.path(), "build", &[]);

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn a_use_from_plain_php_outside_the_class_map_counts() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, contents: &str| {
        let path = directory.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    };
    write("sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n");
    write("app/Carts.sharp", "namespace App;\n\npublic class Carts\n{\n    public int total() => 1;\n}\n");
    // Neither declares a class, and no setting of the project names either folder.
    write("bootstrap/providers.php", "<?php\n\nreturn [App\\Carts::class];\n");
    write(
        "routes/web.php",
        "<?php\n\n$total = (new App\\Carts())->total();\n$undefined = missing();\n(new App\\Forms())->make(App\\Square::class);\n$element = App\\Element::class;\n",
    );
    write("app/Element.sharp", "namespace App;\n\npublic class Element\n{\n    public required Element() { }\n}\n");
    write(
        "app/Forms.sharp",
        "namespace App;\n\npublic class Forms\n{\n    public Element make(Class<Element> type) => new (type)();\n}\n",
    );
    // An old copy nothing loads, so no class value holds it.
    write(
        "app/Square.sharp",
        "namespace App;\n\npublic class Square : Element\n{\n    public required Square() : super() { }\n}\n",
    );
    write(
        "docs/old.php",
        "<?php\n\nnamespace App;\n\nclass Square extends Element {}\n\nfinal class Gone extends Element\n{\n    public function __construct() {}\n}\n",
    );

    let output = run(directory.path(), "build", &[]);
    let written = String::from_utf8_lossy(&output.stderr).into_owned() + &String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success(), "build: {written}");
}
