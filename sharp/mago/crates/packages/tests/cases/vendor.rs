use std::fs;
use std::path::Path;
use std::path::PathBuf;

use mago_packages::lock::Lock;
use mago_packages::vendor::Fetched;
use mago_packages::vendor::Root;
use mago_packages::vendor::write;
use serde_json::Value;
use serde_json::json;

use super::serve::cache;

/// The project and the two packages whose `vendor/` Composer 2.11.4 wrote into `fixtures/vendor/expected`.
fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vendor")
}

const LOCK: &str = "\
version: 1
environments:
  default: {packages: [composer: acme/log, composer: acme/old]}
packages:
- composer: acme/log
  version: 1.2.0
  url: https://acme.test/log.zip
  h1: h1:log
- composer: acme/old
  version: 2.0.0
  url: https://acme.test/old.zip
  h1: h1:old
  require: {acme/log: ^1.0}
  provide: {psr/log-implementation: 1.0.0}
  replace: {acme/older: self.version}
";

/// Restores `lock` into a project that holds the fixture's own files.
fn restore(project: &Path, lock: &str) {
    for file in ["app/Shop.php", "database/Seeder.php", "boot.php"] {
        let to = project.join(file);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixtures().join("project").join(file), to).unwrap();
    }
    let lock = Lock::parse(lock).unwrap();
    let folders: Vec<PathBuf> =
        lock.packages.iter().map(|package| fixtures().join("packages").join(&package.name)).collect();
    let fetched: Vec<Fetched<'_>> = lock
        .packages
        .iter()
        .zip(&folders)
        .map(|(package, files)| Fetched { package, files, editable: false, mirrored: false })
        .collect();
    let autoload = json!({"psr-4": {"App\\": "app/"}, "files": ["boot.php"], "classmap": ["database/"]});

    write(project, &Root { name: "acme/shop", version: "1.0.0", autoload: &autoload }, &fetched, false).unwrap();
}

/// What `text` holds, with the end of its autoloader's class names taken out.
fn plain(text: &str) -> String {
    let Some(at) = text.find("Init").filter(|_| text.contains("ComposerAutoloaderInit") || text.contains("StaticInit"))
    else {
        return text.to_owned();
    };
    let suffix: String = text[at + 4..].chars().take_while(char::is_ascii_hexdigit).collect();

    text.replace(&suffix, "")
}

#[test]
fn vendor_loads_what_composers_loads() {
    let project = cache("vendor");

    restore(&project, LOCK);

    for file in [
        "autoload.php",
        "composer/autoload_psr4.php",
        "composer/autoload_namespaces.php",
        "composer/autoload_classmap.php",
        "composer/autoload_files.php",
        "composer/autoload_static.php",
        "composer/autoload_real.php",
        "composer/installed.php",
        "bin/logit",
        "bin/logs",
    ] {
        let written = fs::read_to_string(project.join("vendor").join(file)).unwrap();
        let composers = fs::read_to_string(fixtures().join("expected").join(file)).unwrap();
        assert_eq!(plain(&written), plain(&composers), "{file}");
    }
    assert!(project.join("vendor/acme/log/src/Logger.php").is_file());
}

#[cfg(unix)]
#[test]
fn a_packages_programs_run_from_vendor_bin() {
    let project = cache("vendor-programs");

    restore(&project, LOCK);

    // The shell program's proxy runs the package's file, which is no program in the fixture.
    let ran = mago_database::process::output(&mut std::process::Command::new(project.join("vendor/bin/logs"))).unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "logs\n", "{}", String::from_utf8_lossy(&ran.stderr));
}

#[test]
fn installed_json_records_each_package_as_composers_does() {
    let project = cache("vendor-installed");

    restore(&project, LOCK);

    let read = |path: PathBuf| {
        let mut record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        for package in record["packages"].as_array_mut().unwrap() {
            // Each names the archive it came from.
            package.as_object_mut().unwrap().remove("dist");
        }

        record
    };
    assert_eq!(
        read(project.join("vendor/composer/installed.json")),
        read(fixtures().join("expected/composer/installed.json"))
    );
}

#[test]
fn a_package_the_lock_drops_leaves_vendor() {
    let project = cache("vendor-dropped");
    restore(&project, LOCK);

    let (head, entries) = LOCK.split_once("- composer: acme/log").unwrap();
    let old = &entries[entries.find("- composer: acme/old").unwrap()..];
    let without = format!("{}{old}", head.replace("composer: acme/log, ", ""));
    restore(&project, &without);

    assert!(!project.join("vendor/acme/log").exists());
    assert!(!project.join("vendor/bin/logit").exists());
    let psr4 = fs::read_to_string(project.join("vendor/composer/autoload_psr4.php")).unwrap();
    assert!(!psr4.contains("acme/log"), "{psr4}");
}

/// As Laravel's script for Composer's `post-autoload-dump` does, so a published app never loads the providers of a
/// package its `vendor/` doesn't hold.
#[test]
fn an_install_of_laravel_clears_the_package_caches_of_the_one_before() {
    let project = cache("vendor-laravel");
    let caches = ["bootstrap/cache/config.php", "bootstrap/cache/packages.php", "bootstrap/cache/services.php"]
        .map(|file| project.join(file));
    fs::create_dir_all(project.join("bootstrap/cache")).unwrap();
    for cache in &caches {
        fs::write(cache, "<?php return [];\n").unwrap();
    }

    restore(&project, LOCK);
    assert!(caches.iter().all(|cache| cache.is_file()), "a project with no Laravel keeps them");

    let lock = Lock::parse(&LOCK.replace("acme/log", "laravel/framework")).unwrap();
    let files = fixtures().join("packages/acme/log");
    let framework = lock.packages.iter().find(|package| package.name == "laravel/framework").unwrap();
    let fetched = [Fetched { package: framework, files: &files, editable: false, mirrored: false }];
    let autoload = json!({});
    write(&project, &Root { name: "acme/shop", version: "1.0.0", autoload: &autoload }, &fetched, true).unwrap();

    assert!(!caches.iter().any(|cache| cache.exists()));
}
