use std::io::Cursor;
use std::io::Write;

use mago_packages::install::InstallError;
use mago_packages::install::Store;
use mago_packages::lock::Lock;
use mago_packages::lock::Package;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::serve::Served;
use super::serve::cache;
use super::serve::serve_bytes;

/// A zip of `files`, each a path and what it holds.
fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, holds) in files {
        zip.start_file(*path, SimpleFileOptions::default()).unwrap();
        zip.write_all(holds.as_bytes()).unwrap();
    }

    zip.finish().unwrap().into_inner()
}

/// The archive a forge serves of a package: its files in one folder.
fn log() -> Vec<u8> {
    zip(&[("php-fig-log-f16e1d5/composer.json", "{}"), ("php-fig-log-f16e1d5/src/Log.php", "<?php\n")])
}

fn served(archive: Vec<u8>) -> Served {
    serve_bytes(vec![("/log.zip".to_owned(), 200, archive)])
}

fn locked(url: &str, h1: &str) -> Package {
    let text = format!(
        "version: 1\nenvironments:\n  default: {{packages: [composer: psr/log]}}\npackages:\n- composer: psr/log\n  \
         version: 3.0.2\n  url: {url}/log.zip\n  h1: {h1}\n"
    );

    Lock::parse(&text).unwrap().packages.remove(0)
}

/// The hash `sharp.lock` gets for `archive`.
fn hash_of(test: &str, archive: Vec<u8>) -> String {
    let registry = served(archive);
    let store = Store::new(cache(test));

    store.add("psr/log", &format!("{}/log.zip", registry.url), None).unwrap().h1
}

#[test]
fn a_locked_package_is_fetched_once_and_then_read_from_the_cache() {
    let h1 = hash_of("install-hash", log());
    let registry = served(log());
    let store = Store::new(cache("install-once"));
    let package = locked(&registry.url, &h1);

    let files = store.get(&package, None).unwrap();

    assert_eq!(std::fs::read_to_string(files.join("src/Log.php")).unwrap(), "<?php\n");
    assert_eq!(store.get(&package, None).unwrap(), files);
    assert_eq!(registry.requests.lock().unwrap().len(), 1);
}

#[test]
fn a_cached_file_that_changed_is_refused() {
    let h1 = hash_of("install-changed-hash", log());
    let registry = served(log());
    let store = Store::new(cache("install-changed"));
    let package = locked(&registry.url, &h1);
    let files = store.get(&package, None).unwrap();

    std::fs::write(files.join("src/Log.php"), "<?php echo 1;\n").unwrap();

    assert_eq!(
        store.get(&package, None).unwrap_err().to_string(),
        "psr/log 3.0.2 does not match sharp.lock. Its files changed since they were locked."
    );
}

#[test]
fn a_download_that_is_not_what_was_locked_is_refused_and_not_kept() {
    let h1 = hash_of("install-other-hash", log());
    let registry = served(zip(&[("log/composer.json", "{\"other\": true}")]));
    let folder = cache("install-other");
    let store = Store::new(folder.clone());

    let error = store.get(&locked(&registry.url, &h1), None).unwrap_err();

    assert!(matches!(error, InstallError::Changed { .. }), "{error}");
    assert_eq!(std::fs::read_dir(folder.join("psr/log")).unwrap().count(), 0);
}

#[test]
fn an_archive_that_reaches_outside_its_package_is_refused() {
    let written = zip(&[("../escaped.php", "<?php\n")]);
    let mut linked = ZipWriter::new(Cursor::new(Vec::new()));
    linked.add_symlink("out", "../../..", SimpleFileOptions::default()).unwrap();

    for (test, archive) in [("install-written", written), ("install-linked", linked.finish().unwrap().into_inner())] {
        let registry = served(archive);
        let store = Store::new(cache(test));

        let error = store.add("psr/log", &format!("{}/log.zip", registry.url), None).unwrap_err();

        assert!(matches!(error, InstallError::Archive { .. }), "{error}");
    }
}
