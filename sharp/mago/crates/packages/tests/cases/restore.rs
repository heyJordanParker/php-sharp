use std::fs;
use std::path::Path;

use mago_packages::install::Store;
use mago_packages::restore::Member;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::Restored;
use mago_packages::restore::Source;
use mago_packages::restore::Update;
use mago_packages::restore::restore_workspace;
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
        platform: None,
    };
    let project = Project {
        folder,
        root: Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) },
        request: Request {
            project: "acme/shop".to_owned(),
            requires: vec![listed("acme/shared", range)],
            ..Request::default()
        },
        sources: vec![Source {
            name: "acme/shared".to_owned(),
            address: format!("../{shared}"),
            folder: Some(false),
            platform: None,
            overrides: false,
        }],
        neighbors: Vec::new(),
        update: Update::Nothing,
        production: false,
        platform: "linux-64",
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
fn an_override_replaces_the_source_of_a_package_another_asks_for_until_it_is_dropped() {
    let folder = cache("restore-override");
    for (name, manifest) in [
        ("app", r#"{"name": "acme/app", "version": "1.0.0", "require": {"acme/deep": "^1.0"}}"#),
        ("deep", r#"{"name": "acme/deep", "version": "1.0.0"}"#),
        ("fork", r#"{"name": "acme/deep", "version": "9.0.0"}"#),
    ] {
        let package = cache(&format!("restore-override-{name}"));
        fs::create_dir_all(&package).unwrap();
        fs::write(package.join("composer.json"), manifest).unwrap();
    }
    fs::create_dir_all(&folder).unwrap();
    let source = |name: &str, at: &str, overrides: bool| Source {
        name: format!("acme/{name}"),
        address: format!("../restore-override-{at}"),
        folder: Some(false),
        platform: None,
        overrides,
    };
    let restore = |mode: Mode, sources: Vec<Source>, overrides: Vec<(String, String)>| {
        let project = Project {
            folder: &folder,
            root: Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) },
            request: Request {
                project: "acme/shop".to_owned(),
                requires: vec![Listed {
                    name: "acme/app".to_owned(),
                    range: "*".to_owned(),
                    channel: None,
                    feature: None,
                    platform: None,
                }],
                overrides,
                ..Request::default()
            },
            sources,
            neighbors: Vec::new(),
            update: Update::Nothing,
            production: false,
            platform: "linux-64",
        };

        project.restore(mode, &Store::new(cache("restore-store")), || Ok(Vec::new())).map_err(|error| error.to_string())
    };
    let forked = || {
        let sources = vec![source("app", "app", false), source("deep", "fork", true)];

        (sources, vec![("acme/deep".to_owned(), "*".to_owned())])
    };

    let (sources, overrides) = forked();
    assert_eq!(restore(Mode::Update, sources, overrides).unwrap(), Restored { locked: Some(2), installed: 2 });
    let deep = fs::read_to_string(folder.join("vendor/acme/deep/composer.json")).unwrap();
    assert!(deep.contains("9.0.0"), "{deep}");
    let (sources, overrides) = forked();
    assert_eq!(restore(Mode::Locked, sources, overrides).unwrap().locked, None);

    // Without the override, the folder is no source of the package, so the lock is behind.
    let listed = vec![source("app", "app", false), source("deep", "deep", false)];
    let behind = restore(Mode::Locked, vec![source("app", "app", false)], Vec::new()).unwrap_err();
    assert_eq!(behind, BEHIND);
    assert_eq!(restore(Mode::Update, listed, Vec::new()).unwrap().locked, Some(2));

    // An override of a package nothing asks for leaves the lock as it is.
    let mut unused = vec![source("app", "app", false), source("deep", "deep", false)];
    unused.push(source("unused", "fork", true));
    assert_eq!(restore(Mode::Locked, unused, vec![("acme/unused".to_owned(), "*".to_owned())]).unwrap().locked, None);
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
        platform: None,
    };
    let source = |name: &str| Source {
        name: format!("acme/{name}"),
        address: format!("../restore-production-{name}"),
        folder: Some(false),
        platform: None,
        overrides: false,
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
            neighbors: Vec::new(),
            update: Update::Nothing,
            production,
            platform: "linux-64",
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

#[test]
fn a_workspace_has_one_lock_and_reads_each_neighbor_as_it_is_now() {
    let root = cache("restore-workspace");
    let (app, library) = (root.join("services/api"), root.join("services/billing"));
    for folder in [&app, &library] {
        fs::create_dir_all(folder.join("tests")).unwrap();
    }
    let holds = |version: &str| format!(r#"{{"name": "acme/billing", "version": "{version}"}}"#);
    fs::write(library.join("composer.json"), holds("1.0.0")).unwrap();
    let listed = || Listed {
        name: "acme/billing".to_owned(),
        range: "*".to_owned(),
        channel: None,
        feature: None,
        platform: None,
    };
    let restore = |mode: Mode| {
        let member = |path: &str, requires: Vec<Listed>| Member {
            path: path.to_owned(),
            installs: true,
            project: Project {
                folder: if requires.is_empty() { &library } else { &app },
                root: Root { name: "acme/shop", version: "1.0.0", autoload: &serde_json::Value::Null },
                sources: requires
                    .iter()
                    .map(|one| Source {
                        name: one.name.clone(),
                        address: "../billing".to_owned(),
                        folder: Some(false),
                        platform: None,
                        overrides: false,
                    })
                    .collect(),
                neighbors: requires.iter().map(|one| one.name.clone()).collect(),
                request: Request { project: path.to_owned(), requires, ..Request::default() },
                update: Update::Nothing,
                production: false,
                platform: "linux-64",
            },
        };
        let members = [member("services/api", vec![listed()]), member("services/billing", Vec::new())];

        restore_workspace(&root, &members, mode, &Store::new(cache("restore-workspace-store")), || Ok(Vec::new()))
            .map_err(|error| error.to_string())
    };

    let restored = restore(Mode::Update).unwrap();
    assert_eq!((restored.locked, restored.projects), (Some(1), 2));
    assert_eq!(restored.installed, [("services/api".to_owned(), 1), ("services/billing".to_owned(), 0)]);
    assert!(app.join("vendor/acme/billing/composer.json").is_file());
    assert!(!app.join("vendor/acme/billing/tests").exists());
    assert!(!app.join("sharp.lock").exists());
    assert_eq!(restore(Mode::Locked).unwrap().locked, None);

    // A project's own lock joins the root's.
    fs::copy(root.join("sharp.lock"), app.join("sharp.lock")).unwrap();
    assert_eq!(restore(Mode::Update).unwrap().joined, ["services/api"]);
    assert!(!app.join("sharp.lock").exists());

    fs::write(library.join("composer.json"), holds("2.0.0")).unwrap();
    assert_eq!(restore(Mode::Locked).unwrap().locked, None);
    fs::write(library.join("composer.json"), r#"{"name": "acme/billing", "require": {"ext-nope": "*"}}"#).unwrap();
    assert_eq!(restore(Mode::Locked).unwrap_err(), BEHIND);
}
