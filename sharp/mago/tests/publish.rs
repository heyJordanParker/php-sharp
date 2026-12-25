//! Runs `sharp publish` on a project that mixes PHP# and PHP files, with a PHP# package in `vendor/`.

mod common;

use std::path::Path;
use std::process::Command;
use std::process::Output;

use mago_database::process;

use common::compiling::MONEY;
use common::compiling::ORDER;
use common::compiling::compile_lines;
use common::compiling::compile_succeeds;
use common::compiling::files_under;
use common::compiling::generation_files;
use common::compiling::issue_lines;
use common::compiling::newest_generation;
use common::compiling::printed;
use common::compiling::project;
use common::compiling::write;

/// `sharp publish` in `root`, with each issue on one line as `compile_lines` prints it.
fn publish(root: &Path) -> Output {
    process::output(
        Command::new(env!("CARGO_BIN_EXE_sharp"))
            .args(["--no-version-check", "--colors", "never", "publish"])
            .env("MAGO_LOG", "info")
            .env("MAGO_REPORTING_FORMAT", "emacs")
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap()
}

#[test]
fn a_published_project_holds_only_what_the_runtime_reads() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    write(root, "app/Order.sharp", &ORDER.replace("extra + 1", "extra + 2"));
    compile_succeeds(root);
    assert!(root.join(".sharp/analysis-objects").is_dir());
    assert!(root.join(".sharp/inputs.json").is_file());
    let read_before = generation_files(&newest_generation(root));

    let output = publish(root);

    assert!(output.status.success(), "{}", printed(&output));
    let newest = newest_generation(root);
    let listed: Vec<String> =
        files_under(&root.join(".sharp")).into_iter().map(|path| path.display().to_string()).collect();
    let packs: Vec<&String> = listed.iter().filter(|path| path.starts_with("objects/pack/pack-")).collect();
    let [index, pack] = packs[..] else {
        panic!("{listed:?}");
    };
    assert!(index.ends_with(".idx") && pack.ends_with(".pack"), "{listed:?}");
    let generation = format!("generations/{}", newest.file_name().unwrap().to_str().unwrap());
    let mut expected = vec!["autoload.php", "classes.php", "exports.php", &generation, index, pack];
    expected.sort();
    assert_eq!(listed, expected);
    assert_eq!(generation_files(&newest), read_before);
}

#[test]
fn two_publishes_of_the_same_source_write_the_same_files() {
    let published: Vec<_> = (0..2)
        .map(|_| {
            let directory = project(ORDER, MONEY);
            let root = directory.path();
            let output = publish(root);
            assert!(output.status.success(), "{}", printed(&output));
            // A pack is named by the hash of what it holds.
            (files_under(&root.join(".sharp")), std::fs::read(newest_generation(root)).unwrap())
        })
        .collect();

    assert_eq!(published[0], published[1]);
}

#[test]
fn a_publish_with_a_refused_file_exits_1_and_deletes_nothing() {
    let directory = project(ORDER, MONEY);
    let root = directory.path();
    compile_succeeds(root);
    write(root, "app/Order.sharp", &ORDER.replace("return extra + 1;", "return \"text\";"));
    let refused = compile_lines(root);
    assert_eq!(refused.status.code(), Some(1), "{}", printed(&refused));
    let before = files_under(&root.join(".sharp"));

    let output = publish(root);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert_eq!(issue_lines(&output), issue_lines(&refused));
    assert_eq!(files_under(&root.join(".sharp")), before);
}

/// The refused push of an image leaves the project with what its tests use.
#[cfg(unix)]
/// An install as a release archive unpacks one, whose engine host only says which platform it is.
fn install() -> tempfile::TempDir {
    let install = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let libexec = install.path().join("libexec/sharp");
    std::fs::create_dir_all(install.path().join("bin")).unwrap();
    std::fs::create_dir_all(&libexec).unwrap();
    std::fs::hard_link(env!("CARGO_BIN_EXE_sharp"), install.path().join("bin/sharp")).unwrap();
    common::script(&libexec.join("php-http"), "echo '{\"php\":\"8.4.0\"}'\n");
    std::fs::write(libexec.join("composer.phar"), "").unwrap();

    install
}

/// The `sharp` of `install`, run with `arguments` in `root`.
fn installed(install: &tempfile::TempDir, root: &Path, arguments: &[&str]) -> Output {
    process::output(
        Command::new(install.path().join("bin/sharp"))
            .args(["--no-version-check", "--colors", "never"])
            .args(arguments)
            .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
            .current_dir(root),
    )
    .unwrap()
}

#[test]
fn a_container_publish_of_a_fresh_checkout_compiles_against_what_it_installs() {
    let install = install();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("shop");
    let billing = "[workspace]\nname = \"acme/billing\"\nnamespace = \"Acme\"\nlibrary = true\n";
    write(directory.path(), "billing/sharp.toml", billing);
    write(directory.path(), "billing/app/Money.sharp", MONEY);
    write(
        &root,
        "sharp.toml",
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\nlibrary = true\n\n\
         [dependencies]\n\"acme/billing\" = { path = \"../billing\" }\n\n\
         [container]\nbase-image = \"127.0.0.1:1/php:1\"\n",
    );
    write(
        &root,
        "app/Order.sharp",
        "namespace App;\n\nimport Acme.Money;\n\npublic class Order\n{\n    public int total() => new Money().cents();\n}\n",
    );

    let output = installed(&install, &root, &["publish", "--container", "--registry", "127.0.0.1:1"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("127.0.0.1:1"), "{}", printed(&output));
    assert!(!printed(&output).contains("Acme.Money"), "{}", printed(&output));
}

#[test]
fn a_container_publish_that_fails_keeps_what_a_feature_lists_in_vendor() {
    let install = install();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("shop");
    write(directory.path(), "fixtures/composer.json", "{\"name\": \"acme/fixtures\", \"version\": \"1.0.0\"}\n");
    write(
        &root,
        "sharp.toml",
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n\
         [feature.test.dependencies]\n\"acme/fixtures\" = { path = \"../fixtures\" }\n\n\
         [container]\nbase-image = \"127.0.0.1:1/php:1\"\n",
    );
    write(&root, "app/Module.sharp", "namespace App;\n\nmodule\n{}\n");
    let sharp = |arguments: &[&str]| installed(&install, &root, arguments);
    let restored = sharp(&["restore"]);
    assert!(restored.status.success(), "{}", printed(&restored));
    let fixtures = root.join("vendor/acme/fixtures/composer.json");
    assert!(fixtures.is_file());

    let output = sharp(&["publish", "--container", "--registry", "127.0.0.1:1"]);

    assert_eq!(output.status.code(), Some(1), "{}", printed(&output));
    assert!(printed(&output).contains("127.0.0.1:1"), "{}", printed(&output));
    assert!(fixtures.is_file(), "{}", printed(&output));
}

/// A path folder inside the project is installed as a link to it, so an edit there runs without another restore, and
/// one outside the project is copied again by the next build.
#[test]
fn a_path_folder_inside_the_project_is_used_where_it_is() {
    let install = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let libexec = install.path().join("libexec/sharp");
    std::fs::create_dir_all(install.path().join("bin")).unwrap();
    std::fs::create_dir_all(&libexec).unwrap();
    let sharp = install.path().join("bin/sharp");
    std::fs::hard_link(env!("CARGO_BIN_EXE_sharp"), &sharp).unwrap();
    common::script(&libexec.join("php-http"), "echo '{\"php\":\"8.4.0\"}'\n");
    std::fs::write(libexec.join("composer.phar"), "").unwrap();

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("shop");
    write(directory.path(), "shared/composer.json", "{\"name\": \"acme/shared\", \"version\": \"1.0.0\"}\n");
    write(&root, "database/composer.json", "{\"name\": \"acme/database\", \"version\": \"1.0.0\"}\n");
    write(
        &root,
        "sharp.toml",
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n[dependencies]\n\
         \"acme/database\" = { path = \"database\" }\n\"acme/shared\" = { path = \"../shared\" }\n",
    );
    write(&root, "app/Module.sharp", "namespace App;\n\nmodule\n{}\n");

    let sharp = |command: &str| {
        let ran = process::output(
            Command::new(&sharp)
                .args(["--no-version-check", "--colors", "never", command])
                .env("XDG_CACHE_HOME", Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache"))
                .current_dir(&root),
        )
        .unwrap();
        assert!(ran.status.success(), "{}", printed(&ran));
    };
    sharp("restore");

    write(&root, "database/Seeder.php", "<?php\n");
    write(directory.path(), "shared/Later.php", "<?php\n");
    assert!(root.join("vendor/acme/database/Seeder.php").is_file());
    assert!(!root.join("vendor/acme/shared/Later.php").exists());
    sharp("build");
    assert!(root.join("vendor/acme/shared/Later.php").is_file());
}

/// A new console project lists no package, so it has no sharp.lock to install from.
#[test]
fn a_project_with_a_dependencies_table_and_no_lock_publishes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(root, "sharp.toml", "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n[dependencies]\n");
    write(root, "app/Module.sharp", "namespace App;\n\nmodule\n{}\n");

    let output = publish(root);

    assert!(output.status.success(), "{}", printed(&output));
    assert!(!root.join("sharp.lock").exists());
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let mut command = Command::new("git");
    command.arg("-C").arg(folder).args(["-c", "user.name=test", "-c", "user.email=test@acme.test"]).args(arguments);
    let ran = process::output(&mut command).unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));

    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

#[test]
fn restore_installs_the_git_packages_init_moved() {
    let install = install();
    for (version, range) in [("dev-trunk", "dev-trunk"), ("1.0.0", "^1.0")] {
        let directory = tempfile::tempdir().unwrap();
        let repository = directory.path().join("log");
        write(directory.path(), "log/composer.json", "{\"name\": \"acme/log\"}\n");
        git(&repository, &["init", "--quiet", "--initial-branch=trunk"]);
        git(&repository, &["add", "."]);
        git(&repository, &["commit", "--quiet", "-m", "first"]);
        git(&repository, &["tag", "v1.0.0"]);
        let reference = git(&repository, &["rev-parse", "HEAD"]);
        let url = format!("file://{}", repository.display());
        let root = directory.path().join("shop");
        let composer = serde_json::json!({
            "name": "acme/shop",
            "repositories": [{"type": "vcs", "url": url}],
            "require": {"acme/log": range},
            "autoload": {"psr-4": {"App\\": "app/"}},
        });
        let source = serde_json::json!({"type": "git", "url": url, "reference": reference});
        let lock = serde_json::json!({
            "packages": [{"name": "acme/log", "version": version, "source": source}],
            "packages-dev": [],
        });
        write(&root, "composer.json", &composer.to_string());
        write(&root, "composer.lock", &lock.to_string());
        write(&root, "app/Module.sharp", "namespace App;\n\nmodule\n{}\n");

        for command in ["init", "restore"] {
            let output = installed(&install, &root, &[command]);

            assert!(output.status.success(), "{command} {version}: {}", printed(&output));
        }
        assert!(root.join("vendor/acme/log/composer.json").is_file(), "{version}");
    }
}

#[test]
fn a_folder_package_is_still_found_after_the_project_moves() {
    let install = install();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("build");
    write(
        &root,
        "sharp.toml",
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n[dependencies]\n\
         \"acme/database\" = { path = \"database\" }\n",
    );
    write(&root, "database/composer.json", "{\"name\": \"acme/database\", \"version\": \"1.0.0\"}\n");
    write(&root, "database/Seeder.php", "<?php\n");
    let restored = installed(&install, &root, &["restore"]);
    assert!(restored.status.success(), "{}", printed(&restored));

    let moved = directory.path().join("www");
    std::fs::rename(&root, &moved).unwrap();

    assert!(moved.join("vendor/acme/database/Seeder.php").is_file());
}

/// A new Laravel app moved by `sharp init` holds no PHP# file.
#[test]
fn a_container_publish_of_a_project_with_no_sharp_file_builds_the_image() {
    let install = install();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("shop");
    write(
        &root,
        "sharp.toml",
        "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n\n[container]\nbase-image = \"127.0.0.1:1/php:1\"\n",
    );
    write(&root, "app/Cart.php", "<?php\nnamespace App;\nfinal class Cart {}\n");

    let folder = installed(&install, &root, &["publish"]);
    let output = installed(&install, &root, &["publish", "--container", "--registry", "127.0.0.1:1"]);

    assert!(folder.status.success(), "{}", printed(&folder));

    assert!(printed(&output).contains("127.0.0.1:1"), "{}", printed(&output));
}
