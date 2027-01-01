//! Runs `sharp`, the command that replaces `mago`, on a project that mixes PHP# and PHP files.

use std::path::Path;
use std::process::Command;
use std::process::Output;

#[cfg(unix)]
use mago_database::clock::WATCH_DEADLINE;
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

/// A build of a project nothing changed in since its last build ends with that build, and prints what it printed.
#[test]
fn a_build_with_nothing_changed_prints_what_the_last_one_printed() {
    let directory = lint_workspace("file_get_contents($f)");

    let first = run(directory.path(), "build", &[]);
    let again = run(directory.path(), "build", &[]);

    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(again.status.code(), first.status.code());
    assert_eq!(String::from_utf8_lossy(&again.stdout), String::from_utf8_lossy(&first.stdout));
    assert_eq!(String::from_utf8_lossy(&again.stderr), String::from_utf8_lossy(&first.stderr));
}

/// Each change to what the last build read runs the build again: a PHP# file, a plain PHP file only the linter finds a
/// fault in, and a setting.
#[test]
fn a_build_after_a_change_finds_what_the_change_broke() {
    let printed = |output: &Output| {
        format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
    };
    let directory = lint_workspace("file_get_contents($f)");
    let root = directory.path();
    let (sharp, plain) = (root.join("app/A.sharp"), root.join("src/b.php"));
    let (sharp_before, plain_before) =
        (std::fs::read_to_string(&sharp).unwrap(), std::fs::read_to_string(&plain).unwrap());
    let builds = || run(root, "build", &["--reporting-format", "short"]);
    assert!(builds().status.success());

    std::fs::write(&sharp, sharp_before.replace("=> 1", "=> \"one\"")).unwrap();
    let broken = builds();
    assert_eq!(broken.status.code(), Some(1), "{}", printed(&broken));
    assert!(printed(&broken).contains("app/A.sharp"), "{}", printed(&broken));
    std::fs::write(&sharp, &sharp_before).unwrap();
    assert!(builds().status.success());

    std::fs::write(&plain, plain_before.replace("file_get_contents", "@file_get_contents")).unwrap();
    let linted = builds();
    assert_eq!(linted.status.code(), Some(1), "{}", printed(&linted));
    assert!(printed(&linted).contains("no-error-control-operator"), "{}", printed(&linted));
    std::fs::write(&plain, &plain_before).unwrap();
    assert!(builds().status.success());

    std::fs::write(root.join("mago.toml"), "[source]\nexcludes = [\"src\"]\n").unwrap();
    let configured = builds();
    assert!(printed(&configured).contains("No files found to lint."), "{}", printed(&configured));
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

/// `migrations add` and `database update` each write a class of their own into the compiled folder, build the project
/// with it and run it, so the build keeps it, in a library as in an app.
#[test]
fn a_library_runs_the_programs_migrations_add_and_database_update_write() {
    let install = crate::common::compiling::linked_install();
    let libexec = install.sharp.parent().unwrap().with_file_name("libexec").join("sharp");
    crate::common::script(&libexec.join("php-http"), "test -f \"$2\" && echo \"ran $2\"\n");
    std::fs::write(libexec.join("composer.phar"), "").unwrap();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("app/Data")).unwrap();
    std::fs::write(
        root.join("sharp.toml"),
        "[workspace]\nname = \"acme/store\"\nnamespace = \"App\"\nlibrary = true\n",
    )
    .unwrap();
    std::fs::write(
        root.join("app/Data/Word.sharp"),
        "namespace App.Data;\n\nimport Sharp.Data.Key;\nimport Sharp.Data.Table;\n\n[Table(\"words\")]\npublic class Word\n{\n    [Key]\n    public late int id { get; private set; }\n\n    public string text { get; set; } = \"\";\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("app/Data/AppData.sharp"),
        "namespace App.Data;\n\nimport Sharp.Data.Database;\nimport Sharp.Data.DbContext;\nimport Sharp.Data.DbSet;\n\npublic class AppData : DbContext\n{\n    public AppData(Database database) : super(database) {}\n\n    public DbSet<Word> words => this.set<Word>();\n}\n",
    )
    .unwrap();
    let module = |imports: &str, bindings: &str| {
        std::fs::write(
            root.join("app/Module.sharp"),
            format!("namespace App;\n\nimport Sharp.Data.Database;\n{imports}import Sharp.Data.SystemSqliteDatabase;\n\nmodule\n{{\n    singleton Database = new SystemSqliteDatabase(\"app.db\");\n{bindings}}}\n"),
        )
        .unwrap();
    };
    module("", "");
    let ran = |arguments: &[&str], program: &str| {
        let output = process::output(
            Command::new(&install.sharp)
                .args(["--no-version-check", "--colors", "never"])
                .args(arguments)
                .current_dir(root),
        )
        .unwrap();

        let printed = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(output.status.success(), "{printed}{}", String::from_utf8_lossy(&output.stderr));
        assert!(printed.contains(&format!("ran {program}")), "{printed}");
    };

    ran(&["migrations", "add", "First"], ".sharp/migrations-add/SharpMigrationsAdd.sharp");
    // The engine here is a script, so `migrations add` wrote no migration.
    std::fs::create_dir_all(root.join("app/Migrations")).unwrap();
    std::fs::write(
        root.join("app/Migrations/M20261226000000_First.sharp"),
        "namespace App.Migrations;\n\nimport Sharp.Data.Migration;\nimport Sharp.Data.MigrationBuilder;\n\npublic class M20261226000000_First : Migration\n{\n    public override string id => \"M20261226000000_First\";\n\n    public override void up(MigrationBuilder schema) => schema.sql(\"CREATE TABLE words (id INTEGER PRIMARY KEY)\");\n\n    public override void down(MigrationBuilder schema) => schema.dropTable(\"words\");\n}\n",
    )
    .unwrap();
    module("import Sharp.Data.Migrations;\n", "    transient Migrations = Migrations;\n");
    ran(&["database", "update"], ".sharp/database-update/SharpDatabaseUpdate.sharp");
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

/// `sharp test --no-run --watch` checks the tests again on each save, and prints each save's result between its
/// "changed." line and its "Watching for changes." line, on one pipe, as a program that reads it needs.
#[cfg(unix)]
#[test]
fn a_test_watch_prints_each_save_s_errors_as_one_round() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let test = "namespace Tests;\n\nimport Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\npublic class StepTests\n{\n    [Test]\n    public void steps()\n    {\n        Expect.that(this.one() == 1);\n    }\n\n    private int one() => 1;\n}\n";
    crate::common::compiling::write(root, "sharp.toml", "[workspace]\nname = \"app/stepped\"\nnamespace = \"App\"\n");
    crate::common::compiling::write(
        root,
        "app/Commands.sharp",
        "namespace App;\n\nimport Sharp.System.ExitCode;\n\npublic class Commands\n{\n    public ExitCode main() => ExitCode.success;\n}\n",
    );
    crate::common::compiling::write(root, "tests/StepTests.sharp", test);
    let watch = crate::common::Watch::start(
        Command::new("sh")
            .args(["-c", "exec \"$0\" \"$@\" >&2", env!("CARGO_BIN_EXE_sharp")])
            .args(["--no-version-check", "--colors", "never", "test", "--no-run", "--watch"])
            .env("MAGO_LOG", "info")
            .env_remove("GITHUB_ACTIONS")
            .current_dir(root),
        WATCH_DEADLINE,
    );
    let rounds = |seen: &str| seen.matches("Watching for changes").count();
    let round = |number: usize| watch.log().split("Watching for changes").nth(number).unwrap_or_default().to_owned();

    assert!(watch.until(|seen| rounds(seen) >= 1), "{}", watch.log());
    crate::common::compiling::write(
        root,
        "tests/StepTests.sharp",
        &test.replace("private int one", "private string one"),
    );
    assert!(watch.until(|seen| rounds(seen) >= 2), "{}", watch.log());
    crate::common::compiling::write(root, "tests/StepTests.sharp", test);
    assert!(watch.until(|seen| rounds(seen) >= 3), "{}", watch.log());

    let (first, broken, repaired) = (round(0), round(1), round(2));
    let log = watch.stop();
    assert!(first.contains("No issues found."), "{log}");
    assert!(broken.contains("tests/StepTests.sharp changed."), "{log}");
    assert!(broken.contains("error: found"), "{log}");
    assert!(repaired.contains("tests/StepTests.sharp changed."), "{log}");
    assert!(repaired.contains("No issues found."), "{log}");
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

#[cfg(unix)]
mod stops {
    use std::process::Child;
    use std::process::ExitStatus;
    use std::process::Stdio;
    use std::time::Duration;

    use mago_database::clock::poll_until;

    use super::*;
    use crate::common;
    use crate::common::compiling::CopiedInstall;
    use crate::common::compiling::linked_install;
    use crate::common::compiling::write;

    /// How long after `sharp` is stopped every process it started has ended.
    const ENDED_WITHIN: Duration = Duration::from_secs(2);

    /// A `sharp` installed as a release's archive lays it out, whose engine host is a script that runs `steps`, which
    /// write the id of each process to stop to `$processes`, and a project for it to run.
    struct Stopped {
        install: CopiedInstall,
        project: tempfile::TempDir,
    }

    impl Stopped {
        fn new(steps: &str) -> Self {
            let install = linked_install();
            let libexec = install.sharp.parent().unwrap().with_file_name("libexec").join("sharp");
            let project = tempfile::tempdir().unwrap();
            let processes = project.path().join("processes");
            common::script(&libexec.join("php-http"), &format!("processes='{}'\n{steps}\n", processes.display()));
            std::fs::write(libexec.join("composer.phar"), "").unwrap();
            let root = project.path();
            write(root, "sharp.toml", "[workspace]\nname = \"app/tested\"\nnamespace = \"App\"\n");
            write(
                root,
                "app/Web.sharp",
                "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    public void main(HttpContext context)\n    {\n        context.response.write(\"ok\");\n    }\n}\n",
            );
            write(
                root,
                "tests/LoopTests.sharp",
                "namespace Tests;\n\nimport Sharp.Testing.Expect;\nimport Sharp.Testing.Test;\n\npublic class LoopTests\n{\n    [Test]\n    public void loops()\n    {\n        int n = 1;\n        while (n > 0) {\n            n = n % 7 + 1;\n        }\n        Expect.that(false);\n    }\n}\n",
            );

            Self { install, project }
        }

        /// Starts `sharp <command>` in the project, and waits until its engine host recorded `count` processes.
        fn start(&self, command: &[&str], count: usize) -> Running {
            let processes = self.project.path().join("processes");
            std::fs::write(&processes, "").unwrap();
            let printed = self.project.path().join("printed");
            let log = std::fs::File::create(&printed).unwrap();
            let sharp = process::spawn(
                Command::new(&self.install.sharp)
                    .args(["--no-version-check", "--colors", "never"])
                    .args(command)
                    .current_dir(self.project.path())
                    .stdin(Stdio::null())
                    .stdout(log.try_clone().unwrap())
                    .stderr(log),
            )
            .unwrap();
            let mut running = Running { sharp, processes: Vec::new() };
            let recorded = poll_until(WATCH_DEADLINE, || {
                let written = std::fs::read_to_string(&processes).unwrap();
                running.processes = written.split_whitespace().map(|id| id.parse().unwrap()).collect();

                written.ends_with('\n') && running.processes.len() == count
            });
            assert!(recorded, "sharp {command:?}: {}", std::fs::read_to_string(&printed).unwrap());

            running
        }
    }

    /// A running `sharp` and the processes it started, all of which dropping it kills, so a failed test leaves none.
    struct Running {
        sharp: Child,
        processes: Vec<libc::pid_t>,
    }

    impl Running {
        /// Sends `signal` to `sharp` alone, and returns how it ended.
        fn stop(&mut self, signal: libc::c_int) -> ExitStatus {
            let id = libc::pid_t::try_from(self.sharp.id()).unwrap();
            // SAFETY: `kill` only sends a signal, to a child this test has not waited for.
            assert_eq!(unsafe { libc::kill(id, signal) }, 0);
            assert!(poll_until(ENDED_WITHIN, || self.sharp.try_wait().unwrap().is_some()), "sharp ran on");

            self.sharp.wait().unwrap()
        }

        fn ended(&self) -> bool {
            // SAFETY: signal 0 only asks whether the process is there.
            poll_until(ENDED_WITHIN, || self.processes.iter().all(|&id| unsafe { libc::kill(id, 0) } != 0))
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            for &id in &self.processes {
                // SAFETY: `kill` only sends a signal, to a process this test started.
                unsafe { libc::kill(id, libc::SIGKILL) };
            }
            self.sharp.kill().ok();
            self.sharp.wait().ok();
        }
    }

    #[test]
    fn a_stopped_watch_leaves_no_server() {
        let stopped = Stopped::new("echo $$ >> \"$processes\"\nexec sleep 1000");

        for (signal, code) in [(libc::SIGHUP, None), (libc::SIGINT, Some(0)), (libc::SIGTERM, Some(0))] {
            let mut running = stopped.start(&["watch"], 1);
            // The server stays in `sharp`'s process group, so it reads what the developer types.
            // SAFETY: `getpgid` only reads the group of a process.
            let groups = [running.processes[0], libc::pid_t::try_from(running.sharp.id()).unwrap()]
                .map(|id| unsafe { libc::getpgid(id) });
            assert_eq!(groups[0], groups[1]);

            let status = running.stop(signal);

            assert!(running.ended(), "the server ran on after signal {signal}");
            assert_eq!(status.code(), code, "signal {signal}");
        }
    }

    #[test]
    fn a_stopped_test_run_leaves_no_process() {
        // A test that never ends, which started a program of its own.
        let stopped = Stopped::new("sleep 1000 &\necho $$ $! >> \"$processes\"\nwait");

        for command in [&["test"][..], &["test", "--watch"]] {
            for signal in [libc::SIGINT, libc::SIGHUP, libc::SIGTERM] {
                let mut running = stopped.start(command, 2);

                running.stop(signal);

                assert!(running.ended(), "a test process of {command:?} ran on after signal {signal}");
            }
        }
    }
}

#[test]
fn guide_prints_a_topic_and_names_the_nearest_of_an_unknown_one() {
    let directory = workspace(LAID);

    let list = run(directory.path(), "guide", &[]);
    let page = run(directory.path(), "guide", &["async"]);
    let unknown = run(directory.path(), "guide", &["asinc"]);

    assert!(String::from_utf8_lossy(&list.stdout).lines().any(|line| line.starts_with("async  Mark a method")));
    assert!(String::from_utf8_lossy(&page.stdout).starts_with("# `async`\n\nMark a method"));
    assert_eq!(unknown.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&unknown.stderr), "No topic `asinc`. The nearest are: async.\n");
}

#[test]
fn a_failed_build_ends_with_the_pages_of_its_errors() {
    let directory =
        workspace("namespace Demo;\n\npublic class Report\n{\n    public int total() => strlen(\"a\");\n}\n");

    // A CI run prints its annotations, which name no page, so the test asks for the report a person reads.
    let output = run(directory.path(), "build", &["--reporting-format", "rich"]);
    let said = String::from_utf8_lossy(&output.stdout) + String::from_utf8_lossy(&output.stderr);

    assert_eq!(output.status.code(), Some(1), "{said}");
    assert!(said.contains("To read how this works: sharp guide functions\n"), "{said}");
}
