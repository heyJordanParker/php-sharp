use std::fs;
use std::path::Path;
use std::process::Command;

use mago_packages::install::Store;
use mago_packages::lock::Lock;
use mago_packages::lock::Package;
use mago_packages::solve::Listed;
use mago_packages::solve::Request;
use mago_packages::solve::solve;
use mago_packages::source::held;
use mago_packages::vendor::Fetched;
use mago_packages::vendor::Root;
use mago_packages::vendor::write;
use serde_json::json;

use super::serve::cache;
use super::serve::serve_bytes;

fn git(folder: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.arg("-C").arg(folder).args(["-c", "user.name=test", "-c", "user.email=test@acme.test"]).args(arguments);
    let ran = mago_database::process::output(&mut command).unwrap();
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
}

/// Commits a package of `name`, whose one class file says `says`, under `inside` of the repository.
fn commit(repository: &Path, inside: &str, says: &str) {
    let folder = repository.join(inside);
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join("composer.json"), r#"{"name": "acme/fork", "autoload": {"psr-4": {"Fork\\": "src/"}}}"#)
        .unwrap();
    fs::write(folder.join("src/Says.php"), says).unwrap();
    git(repository, &["add", "."]);
    git(repository, &["commit", "--quiet", "-m", says]);
}

/// A repository on the branch `trunk` with one commit.
fn repository(test: &str, inside: &str) -> std::path::PathBuf {
    let repository = cache(test);
    fs::create_dir_all(&repository).unwrap();
    git(&repository, &["init", "--quiet", "--initial-branch=trunk"]);
    commit(&repository, inside, "first");

    repository
}

/// The locked entry of the one package a project takes from a source.
fn locked(folder: &Path, url: &str, h1: &str, named: Option<&str>) -> Package {
    let release = held(folder, "acme/fork", url, named).unwrap();
    let request = Request {
        project: "acme/shop".to_owned(),
        requires: vec![Listed {
            name: "acme/fork".to_owned(),
            range: "*".to_owned(),
            channel: None,
            feature: None,
            platform: None,
        }],
        fixed: vec![("acme/fork".to_owned(), release)],
        ..Request::default()
    };
    let chosen = solve(&request, &[]).unwrap();

    Package::new(&chosen[0], None, h1.to_owned())
}

#[test]
fn a_git_package_is_locked_to_its_commit_and_restored_from_it() {
    let repository = repository("git-origin", "");
    let url = format!("git+{}?branch=trunk", repository.display());
    let added = Store::new(cache("git-add")).add("acme/fork", &url).unwrap();
    let package = locked(&added.folder, &added.url, &added.h1, added.named.as_deref());

    assert_eq!(package.version, "dev-trunk");
    let commit_of_lock = package.url.strip_prefix(&format!("{url}#")).unwrap();
    assert_eq!(commit_of_lock.len(), 40);
    assert!(!added.folder.join(".git").exists());

    // The branch moves on, and the lock still restores the commit it names.
    commit(&repository, "", "second");
    let restored = Store::new(cache("git-restore")).get(&package).unwrap();
    assert_eq!(fs::read_to_string(restored.join("src/Says.php")).unwrap(), "first");
}

#[test]
fn a_git_package_takes_a_tag_and_a_subdirectory() {
    let repository = repository("git-tagged", "php");
    git(&repository, &["tag", "v2.1.0"]);
    commit(&repository, "php", "second");

    let url = format!("git+{}?tag=v2.1.0&subdirectory=php", repository.display());
    let added = Store::new(cache("git-tag")).add("acme/fork", &url).unwrap();

    assert_eq!(added.named.as_deref(), Some("v2.1.0"));
    assert_eq!(fs::read_to_string(added.folder.join("src/Says.php")).unwrap(), "first");
}

#[test]
fn a_git_repository_that_cannot_be_cloned_says_so() {
    let nowhere = cache("git-nowhere");
    let url = format!("git+{}", nowhere.display());

    let refused = Store::new(cache("git-refused")).add("acme/fork", &url).unwrap_err().to_string();

    assert!(refused.starts_with(&format!("can't reach {url}: ")), "{refused}");
}

#[test]
fn an_editable_folder_is_linked_and_read_as_it_is() {
    let shared = cache("folder-shared");
    fs::create_dir_all(shared.join("src")).unwrap();
    fs::write(shared.join("composer.json"), r#"{"name": "acme/fork", "version": "1.4.0"}"#).unwrap();
    fs::write(shared.join("src/Says.php"), "first").unwrap();
    let package = locked(&shared, "../shared", "", None);
    assert_eq!(package.version, "1.4.0");
    let text = Lock::new(vec![package.clone()]).text().unwrap();
    assert!(!text.contains("h1:"), "{text}");

    for (editable, then) in [(true, "second"), (false, "first")] {
        let project = cache(if editable { "folder-linked" } else { "folder-copied" });
        fs::write(shared.join("src/Says.php"), "first").unwrap();
        let fetched = [Fetched { package: &package, files: &shared, editable, mirrored: false }];
        write(&project, &Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) }, &fetched, false).unwrap();

        fs::write(shared.join("src/Says.php"), "second").unwrap();

        assert_eq!(fs::read_to_string(project.join("vendor/acme/fork/src/Says.php")).unwrap(), then);
    }
}

#[test]
fn installed_versions_gives_a_git_packages_commit() {
    let repository = repository("git-reference", "");
    let added =
        Store::new(cache("git-reference-add")).add("acme/fork", &format!("git+{}", repository.display())).unwrap();
    let package = locked(&added.folder, &added.url, &added.h1, added.named.as_deref());
    let project = cache("git-reference-project");

    let fetched = [Fetched { package: &package, files: &added.folder, editable: false, mirrored: false }];
    write(&project, &Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) }, &fetched, false).unwrap();

    let commit = added.url.rsplit_once('#').unwrap().1;
    let installed = fs::read_to_string(project.join("vendor/composer/installed.php")).unwrap();
    assert!(installed.contains(&format!("'reference' => '{commit}'")), "{installed}");
    assert_eq!(package.version, "dev-trunk");
}

#[test]
fn a_source_that_holds_another_package_stops_and_names_it() {
    let folder = cache("source-named");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("composer.json"), r#"{"name": "other/pkg"}"#).unwrap();

    let refused = held(&folder, "acme/fork", "git+https://acme.test/fork?branch=main#0123", None).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "sharp.toml names \"acme/fork\", and https://acme.test/fork holds \"other/pkg\". Write \"other/pkg\" in sharp.toml."
    );
}

#[test]
fn a_source_that_names_no_package_takes_its_key() {
    for (test, manifest) in [("source-no-manifest", None), ("source-no-name", Some("{}"))] {
        let folder = cache(test);
        fs::create_dir_all(&folder).unwrap();
        if let Some(manifest) = manifest {
            fs::write(folder.join("composer.json"), manifest).unwrap();
        }
        let package = locked(&folder, "../shared", "", None);
        let project = cache(&format!("{test}-project"));

        let fetched = [Fetched { package: &package, files: &folder, editable: false, mirrored: false }];
        write(&project, &Root { name: "acme/shop", version: "1.0.0", autoload: &json!({}) }, &fetched, false).unwrap();

        assert_eq!(package.name, "acme/fork");
        let installed = fs::read_to_string(project.join("vendor/composer/installed.php")).unwrap();
        assert!(installed.contains("'acme/fork' => array("), "{installed}");
    }
}

/// A restore that was killed leaves its folder behind, and in a container the next one has the same process id.
#[test]
fn a_folder_a_killed_restore_left_is_no_part_of_the_next_package() {
    let repository = repository("sources-leftover", "");
    let url = format!("git+{}?branch=trunk", repository.display());
    let clean = Store::new(cache("leftover-clean")).add("acme/fork", &url).unwrap();

    let store = cache("leftover-store");
    for number in 0..512 {
        let left = store.join("acme/fork").join(format!(".part-{}-{number}", std::process::id()));
        fs::create_dir_all(&left).unwrap();
        fs::write(left.join("left.txt"), "half a file").unwrap();
    }
    let added = Store::new(store).add("acme/fork", &url).unwrap();

    assert_eq!(added.h1, clean.h1);
    assert!(!added.folder.join("left.txt").exists());
}

#[test]
fn an_archive_at_an_address_is_fetched_and_unpacked() {
    let mut zipped = std::io::Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(&mut zipped);
    zip.start_file("theme-1.0/composer.json", zip::write::SimpleFileOptions::default()).unwrap();
    std::io::Write::write_all(&mut zip, br#"{"name": "acme/theme", "version": "1.0.0"}"#).unwrap();
    zip.finish().unwrap();
    let served = serve_bytes(vec![("/theme-1.0.zip".to_owned(), 200, zipped.into_inner())]);
    let url = format!("{}/theme-1.0.zip", served.url);

    let added = Store::new(cache("archive-url")).add("acme/theme", &url).unwrap();

    assert!(added.folder.join("composer.json").is_file());
    assert_eq!(added.url, url);
}
