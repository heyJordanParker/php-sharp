use std::fs;
use std::path::Path;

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

/// Restores the project in `folder`, which takes `acme/shared` from `../<shared>` and whatever `range` adds.
fn restore(folder: &Path, shared: &str, range: &str, mode: Mode) -> Result<Restored, String> {
    let listed = |name: &str, range: &str| Listed {
        name: name.to_owned(),
        range: range.to_owned(),
        channel: None,
        feature: None,
    };
    let project = Project {
        folder,
        root: Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) },
        request: Request {
            project: "acme/shop".to_owned(),
            requires: vec![listed("acme/shared", range)],
            ..Request::default()
        },
        sources: vec![Source { name: "acme/shared".to_owned(), address: format!("../{shared}"), folder: Some(false) }],
        update: Update::Nothing,
        production: false,
    };

    project.restore(mode, &Store::new(cache("restore-store")), || Ok(Vec::new())).map_err(|error| error.to_string())
}

/// A project folder and, beside it, the package it takes.
fn project(test: &str) -> (std::path::PathBuf, String) {
    let shared = format!("{test}-shared");
    let folder = cache(&shared);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("composer.json"), r#"{"name": "acme/shared", "version": "1.0.0"}"#).unwrap();
    let project = cache(test);
    fs::create_dir_all(&project).unwrap();

    (project, shared)
}

const MISSING: &str = "this project has no sharp.lock. Run `sharp restore`, and commit it.";
const BEHIND: &str =
    "sharp.toml's dependencies changed since sharp.lock was written. Run `sharp restore`, and commit sharp.lock.";

#[test]
fn a_new_project_is_locked_and_installed_unless_the_lock_may_not_change() {
    let (folder, shared) = project("restore-new");

    for mode in [Mode::Locked, Mode::Frozen] {
        assert_eq!(restore(&folder, &shared, "*", mode).unwrap_err(), MISSING);
    }
    assert!(!folder.join("vendor").exists());

    assert_eq!(restore(&folder, &shared, "*", Mode::Update).unwrap(), Restored { locked: Some(1), installed: 1 });
    assert!(folder.join("vendor/acme/shared/composer.json").is_file());
    for mode in [Mode::Update, Mode::Locked, Mode::Frozen] {
        assert_eq!(restore(&folder, &shared, "*", mode).unwrap(), Restored { locked: None, installed: 1 });
    }
}

#[test]
fn a_lock_behind_the_project_is_written_again_refused_or_installed_as_it_is() {
    let (folder, shared) = project("restore-behind");
    restore(&folder, &shared, "*", Mode::Update).unwrap();
    let manifest = cache("restore-behind-shared").join("composer.json");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(&manifest, r#"{"name": "acme/shared", "version": "2.0.0"}"#).unwrap();

    assert_eq!(restore(&folder, &shared, "^2.0", Mode::Locked).unwrap_err(), BEHIND);
    assert_eq!(restore(&folder, &shared, "^2.0", Mode::Frozen).unwrap(), Restored { locked: None, installed: 1 });
    assert_eq!(restore(&folder, &shared, "^2.0", Mode::Update).unwrap(), Restored { locked: Some(1), installed: 1 });
    let lock = fs::read_to_string(folder.join("sharp.lock")).unwrap();
    assert!(lock.contains("version: 2.0.0"), "{lock}");
}

#[test]
fn a_production_restore_leaves_out_what_only_a_feature_lists() {
    let folder = cache("restore-production");
    for name in ["shared", "fixtures"] {
        let package = cache(&format!("restore-production-{name}"));
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("composer.json"), format!(r#"{{"name": "acme/{name}", "version": "1.0.0"}}"#)).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    let listed = |name: &str, feature: Option<&str>| Listed {
        name: format!("acme/{name}"),
        range: "*".to_owned(),
        channel: None,
        feature: feature.map(str::to_owned),
    };
    let source = |name: &str| Source {
        name: format!("acme/{name}"),
        address: format!("../restore-production-{name}"),
        folder: Some(false),
    };
    let restore = |mode: Mode, production: bool| {
        let project = Project {
            folder: &folder,
            root: Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) },
            request: Request {
                project: "acme/shop".to_owned(),
                requires: vec![listed("shared", None), listed("fixtures", Some("test"))],
                ..Request::default()
            },
            sources: vec![source("shared"), source("fixtures")],
            update: Update::Nothing,
            production,
        };

        project.restore(mode, &Store::new(cache("restore-store")), || Ok(Vec::new())).unwrap().installed
    };

    // What `InstalledVersions` reads to tell a development install from a published app.
    let development = || {
        let read = |file: &str| fs::read_to_string(folder.join("vendor/composer").join(file)).unwrap();
        let json: serde_json::Value = serde_json::from_str(&read("installed.json")).unwrap();

        (json["dev"] == true, read("installed.php").contains("'dev' => true"))
    };

    assert_eq!(restore(Mode::Update, false), 2);
    assert!(folder.join("vendor/acme/fixtures/composer.json").is_file());
    assert_eq!(development(), (true, true));

    assert_eq!(restore(Mode::Frozen, true), 1);
    assert!(folder.join("vendor/acme/shared/composer.json").is_file());
    assert!(!folder.join("vendor/acme/fixtures").exists());
    assert_eq!(development(), (false, false));
}
