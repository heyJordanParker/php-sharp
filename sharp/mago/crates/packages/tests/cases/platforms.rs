use std::fs;
use std::path::Path;
use std::path::PathBuf;

use mago_packages::install::Store;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::Restored;
use mago_packages::restore::Source;
use mago_packages::restore::Update;
use mago_packages::solve::Listed;
use mago_packages::solve::Request;
use mago_packages::vendor::Root;
use serde_json::json;

use super::serve::cache;

/// A project folder with the packages `acme/scanner-linux`, `acme/scanner-mac` and `acme/log` beside it.
fn project(test: &str) -> PathBuf {
    let root = cache(test);
    for name in ["scanner-linux", "scanner-mac", "log"] {
        write(&root.join(name), "composer.json", &format!(r#"{{"name": "acme/{name}", "version": "2.0.0"}}"#));
    }
    fs::create_dir_all(root.join("shop")).unwrap();

    root.join("shop")
}

fn write(folder: &Path, file: &str, text: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(file), text).unwrap();
}

fn listed(name: &str, table: Option<&str>) -> Listed {
    Listed {
        name: format!("acme/{name}"),
        range: "*".to_owned(),
        channel: None,
        feature: None,
        platform: table.map(str::to_owned),
    }
}

/// The source of the package `name`, a folder beside the project's.
fn source(name: &str, table: Option<&str>) -> Source {
    Source {
        name: format!("acme/{name}"),
        address: format!("../{name}"),
        folder: Some(false),
        platform: table.map(str::to_owned),
        overrides: false,
    }
}

/// Restores on `platform` the project that asks for `requires` and takes `sources`.
fn run(
    folder: &Path,
    requires: Vec<Listed>,
    sources: Vec<Source>,
    platform: &str,
    mode: Mode,
) -> Result<Restored, String> {
    let project = Project {
        folder,
        root: Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) },
        request: Request { project: "acme/shop".to_owned(), requires, ..Request::default() },
        sources,
        neighbors: Vec::new(),
        update: Update::Nothing,
        production: false,
        platform,
    };
    let store = Store::new(cache("platforms-store"));

    project.restore(mode, &store, || Ok(Vec::new())).map_err(|error| error.to_string())
}

/// Restores on `platform` the project whose tables list `packages`, each with the platform its table names.
fn restore(folder: &Path, packages: &[(&str, Option<&str>)], platform: &str, mode: Mode) -> Result<Restored, String> {
    let requires = packages.iter().map(|&(name, table)| listed(name, table)).collect();
    let sources = packages.iter().map(|&(name, table)| source(name, table)).collect();

    run(folder, requires, sources, platform, mode)
}

/// Restores on Linux the project that asks for the package `name` beside it.
pub fn restore_one(folder: &Path, name: &str) -> Result<Restored, String> {
    restore(folder, &[(name, None)], "linux-64", Mode::Update)
}

fn installed(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder.join("vendor/acme"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();

    names
}

fn lock(folder: &Path) -> String {
    fs::read_to_string(folder.join("sharp.lock")).unwrap()
}

const SCANNERS: &[(&str, Option<&str>)] =
    &[("log", None), ("scanner-linux", Some("linux-64")), ("scanner-mac", Some("osx-arm64"))];

const BEHIND: &str =
    "sharp.toml's dependencies changed since sharp.lock was written. Run `sharp restore`, and commit sharp.lock.";

#[test]
fn one_lock_holds_every_platform_and_each_installs_its_own() {
    let folder = project("platforms-each");

    let on_a_mac = restore(&folder, SCANNERS, "osx-arm64", Mode::Update).unwrap();

    assert_eq!(on_a_mac, Restored { locked: Some(3), installed: 2 });
    assert_eq!(installed(&folder), ["log", "scanner-mac"]);
    let written = lock(&folder);
    assert!(written.starts_with("version: 2\n"), "{written}");
    let environment = "environments:\n  default:\n    packages:\n    - composer: acme/log\n    platforms:\n      \
                       linux-64:\n      - composer: acme/scanner-linux\n      osx-arm64:\n      \
                       - composer: acme/scanner-mac\npackages:\n";
    assert!(written.contains(environment), "{written}");

    let on_linux = restore(&folder, SCANNERS, "linux-64", Mode::Locked).unwrap();

    assert_eq!(on_linux, Restored { locked: None, installed: 2 });
    assert_eq!(installed(&folder), ["log", "scanner-linux"]);
    assert_eq!(lock(&folder), written);

    let on_arm = restore(&folder, SCANNERS, "linux-aarch64", Mode::Locked).unwrap();

    assert_eq!(on_arm, Restored { locked: None, installed: 1 });
    assert_eq!(installed(&folder), ["log"]);
}

#[test]
fn a_linux_machine_writes_the_lock_a_mac_writes() {
    let mac = project("platforms-from-mac");
    let linux = project("platforms-from-linux");

    restore(&mac, SCANNERS, "osx-arm64", Mode::Update).unwrap();
    restore(&linux, SCANNERS, "linux-64", Mode::Update).unwrap();

    assert_eq!(lock(&mac), lock(&linux));
}

#[test]
fn a_project_without_a_platform_table_keeps_the_lock_it_had() {
    let folder = project("platforms-none");

    restore(&folder, &[("log", None)], "linux-64", Mode::Update).unwrap();

    let written = lock(&folder);
    assert!(written.starts_with("version: 1\n"), "{written}");
    assert!(!written.contains("platforms"), "{written}");
}

#[test]
fn a_table_that_is_added_or_taken_out_leaves_the_lock_behind() {
    let folder = project("platforms-behind");
    restore(&folder, &[("log", None)], "linux-64", Mode::Update).unwrap();

    assert_eq!(restore(&folder, SCANNERS, "linux-64", Mode::Locked).unwrap_err(), BEHIND);
    restore(&folder, SCANNERS, "linux-64", Mode::Update).unwrap();
    assert_eq!(restore(&folder, &[("log", None)], "linux-64", Mode::Locked).unwrap_err(), BEHIND);
    // The table of a platform this machine is not.
    assert_eq!(restore(&folder, &SCANNERS[..2], "linux-64", Mode::Locked).unwrap_err(), BEHIND);
}

#[test]
fn a_library_brings_each_platform_what_its_own_tables_list() {
    let folder = project("platforms-library");
    let manifest = "[workspace]\nname = \"acme/scanner\"\nnamespace = \"Acme.Scanner\"\nversion = \"1.0.0\"\n\
                    [target.linux.dependencies]\n\"acme/scanner-linux\" = \"^2\"\n\
                    [target.osx.dependencies]\n\"acme/scanner-mac\" = \"^2\"\n";
    write(&folder.parent().unwrap().join("scanner"), "sharp.toml", manifest);
    let restore = |platform: &str| {
        // The sources a neighbor's tables give its app, each with the platform its table names.
        let sources = [("scanner", None), ("scanner-linux", Some("linux")), ("scanner-mac", Some("osx"))]
            .map(|(name, table)| source(name, table));

        run(&folder, vec![listed("scanner", None)], sources.to_vec(), platform, Mode::Update).unwrap()
    };

    assert_eq!(restore("osx-arm64"), Restored { locked: Some(3), installed: 2 });
    assert_eq!(installed(&folder), ["scanner", "scanner-mac"]);
    assert_eq!(restore("linux-64"), Restored { locked: None, installed: 2 });
    assert_eq!(installed(&folder), ["scanner", "scanner-linux"]);
}
