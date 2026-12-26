use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::io::Write;
use std::path::Path;

use mago_packages::install::Store;
use mago_packages::npm::BunRelease;
use mago_packages::npm::Npm;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::Restored;
use mago_packages::restore::Update;
use mago_packages::solve::Request;
use mago_packages::vendor::Root;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::serve::cache;
use super::serve::serve_bytes;

/// Stands for Bun: it writes down how it was called, and locks what `package.json` asks.
const BUN: &str = r#"#!/bin/sh
case "$1" in
  build) grep -q '"pg"' entry.js || exit 0
         echo 'error: Browser build cannot require() Node.js builtin: "util/types".' >&2
         echo 'error: Browser polyfill for module "node:dns" doesn'"'"'t have a matching export' >&2
         exit 1 ;;
  info) case "$2" in @astrojs/react) echo '{ "react": "^19" }' ;; *) exit 1 ;; esac ;;
  *) echo "$*" >> calls
     case "$*" in *--frozen-lockfile*) ;; *) cp package.json bun.lock ;; esac ;;
esac
"#;

fn release(name: &str) -> BunRelease {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("bun-here/bun", SimpleFileOptions::default().unix_permissions(0o755)).unwrap();
    zip.write_all(BUN.as_bytes()).unwrap();
    let archive = zip.finish().unwrap().into_inner();
    let sha256 = Sha256::digest(&archive).iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat();
    let served = serve_bytes(vec![(format!("/{name}.zip"), 200, archive)]);

    BunRelease { url: format!("{}/{name}.zip", served.url), sha256 }
}

fn npm_project<'project>(folder: &'project Path, taken: &[(&str, &str)], bun: &BunRelease) -> Project<'project> {
    static AUTOLOAD: Value = Value::Null;
    let dependencies = taken.iter().map(|(name, range)| ((*name).to_owned(), (*range).to_owned())).collect();

    Project {
        folder,
        root: Root { name: "acme/shop", version: "1.0.0", autoload: &AUTOLOAD },
        request: Request { project: "acme/shop".to_owned(), ..Request::default() },
        sources: Vec::new(),
        neighbors: Vec::new(),
        update: Update::Nothing,
        production: false,
        npm: Npm { dependencies, bun: Some(bun.clone()), cache: folder.join("cache") },
    }
}

fn restore(folder: &Path, range: Option<&str>, bun: &BunRelease, mode: Mode) -> Result<Restored, String> {
    let taken: Vec<(&str, &str)> = range.map(|range| ("zod", range)).into_iter().collect();

    npm_project(folder, &taken, bun)
        .restore(mode, &Store::new(cache("npm-store")), || Ok(Vec::new()))
        .map_err(|error| error.to_string())
}

#[test]
#[cfg(unix)]
fn bun_installs_what_sharp_toml_takes_from_npm_and_its_lock_is_kept_in_sharp_lock() {
    let folder = cache("npm-locked");
    fs::create_dir_all(&folder).unwrap();
    let bun = release("bun-locked");
    let calls = || fs::read_to_string(folder.join("vendor/.npm/calls")).unwrap();

    assert_eq!(restore(&folder, Some("^4"), &bun, Mode::Update).unwrap(), Restored { locked: Some(1), installed: 1 });
    let manifest = fs::read_to_string(folder.join("vendor/.npm/package.json")).unwrap();
    assert!(manifest.contains("\"zod\": \"^4\""), "{manifest}");
    let lock = fs::read_to_string(folder.join("sharp.lock")).unwrap();
    assert!(lock.contains("zod: ^4") && lock.contains("bun: "), "{lock}");

    // A clone holds `sharp.lock` alone.
    fs::remove_dir_all(folder.join("vendor")).unwrap();
    for mode in [Mode::Update, Mode::Locked, Mode::Frozen] {
        assert_eq!(restore(&folder, Some("^4"), &bun, mode).unwrap(), Restored { locked: None, installed: 1 });
    }
    assert_eq!(calls(), "install --frozen-lockfile --ignore-scripts\n".repeat(3));

    let behind = restore(&folder, Some("^5"), &bun, Mode::Locked).unwrap_err();
    assert!(behind.starts_with("sharp.toml's dependencies changed"), "{behind}");
    assert_eq!(restore(&folder, Some("^5"), &bun, Mode::Update).unwrap(), Restored { locked: Some(1), installed: 1 });
    assert!(calls().ends_with("install --ignore-scripts\n"));

    assert_eq!(restore(&folder, None, &bun, Mode::Update).unwrap(), Restored { locked: Some(0), installed: 0 });
    assert!(!folder.join("vendor/.npm").exists());
    assert!(!fs::read_to_string(folder.join("sharp.lock")).unwrap().contains("npm"));
}

#[test]
fn a_bun_that_is_not_the_pinned_one_is_refused() {
    let folder = cache("npm-wrong");
    fs::create_dir_all(&folder).unwrap();
    let bun = BunRelease { sha256: "0".repeat(64), ..release("bun-wrong") };

    let refused = restore(&folder, Some("^4"), &bun, Mode::Update).unwrap_err();

    assert_eq!(refused, format!("{} is not the Bun this sharp was built with.", bun.url));
    assert!(!folder.join("sharp.lock").exists());
}

#[test]
#[cfg(unix)]
fn a_package_that_needs_a_part_of_node_is_refused_and_not_locked() {
    let folder = cache("npm-node");
    fs::create_dir_all(&folder).unwrap();
    let project = npm_project(&folder, &[("pg", "^8")], &release("bun-node"));

    let refused = project.restore(Mode::Update, &Store::new(cache("npm-store")), || Ok(Vec::new())).unwrap_err();

    assert_eq!(refused.to_string(), "`pg` needs Node's `dns`, and JavaScript runs in the browser only.");
    assert!(!folder.join("sharp.lock").exists());
}

#[test]
#[cfg(unix)]
fn a_peer_brings_the_integration_of_its_name_that_draws_it() {
    let folder = cache("npm-peers");
    let package = folder.join("vendor/.npm/node_modules/react-day-picker");
    fs::create_dir_all(&package).unwrap();
    let peers = r#"{"peerDependencies": {"react": ">=16", "@types/react": "*", "date-fns": "^4", "vue": "^3"},
        "peerDependenciesMeta": {"vue": {"optional": true}}}"#;
    fs::write(package.join("package.json"), peers).unwrap();
    let npm = Npm { dependencies: BTreeMap::new(), bun: Some(release("bun-peers")), cache: folder.join("cache") };

    assert_eq!(npm.integrations(&folder, "react-day-picker").unwrap(), ["@astrojs/react"]);
}
