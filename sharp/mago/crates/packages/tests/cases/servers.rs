use std::collections::BTreeMap;
use std::fs;

use mago_packages::lock::Lock;

use super::serve::cache;

/// The conda crate's test channel, whose `hello` has a 1.0 and a 2.0, the newer of which needs its `greeting`.
fn channel() -> String {
    format!("file://{}/../conda/tests/channel", env!("CARGO_MANIFEST_DIR"))
}

fn pinned(lock: &Lock, platform: &str) -> Vec<String> {
    lock.server("hello", platform)
        .unwrap()
        .iter()
        .map(|program| format!("{} {}", program.name(), program.version()))
        .collect()
}

#[test]
fn a_server_is_pinned_for_every_platform_and_kept_until_its_constraint_leaves_it() {
    let cache = cache("servers-pinned");
    let mut lock = Lock::new(Vec::new());

    assert_eq!(lock.pin_server("hello", &[], &limited("1.*"), &channel(), &cache), Ok(true));
    let mut lock = Lock::parse(&lock.text().unwrap()).unwrap();
    for platform in ["linux-64", "linux-aarch64", "osx-arm64"] {
        assert_eq!(pinned(&lock, platform), ["hello 1.0"]);
    }

    // A newer version in the channel moves nothing.
    assert_eq!(lock.pin_server("hello", &[], &[], &channel(), &cache), Ok(false));
    assert_eq!(pinned(&lock, "osx-arm64"), ["hello 1.0"]);

    assert_eq!(lock.pin_server("hello", &[], &limited("2.*"), &channel(), &cache), Ok(true));
    assert_eq!(pinned(&lock, "osx-arm64"), ["greeting 1.0", "hello 2.0"]);
}

fn limited(range: &str) -> [(String, String); 1] {
    [("hello".to_owned(), range.to_owned())]
}

#[test]
fn an_extension_joins_a_pinned_server_which_stays_at_its_version() {
    let cache = cache("servers-extended");
    let mut lock = Lock::new(Vec::new());
    lock.pin_server("hello", &[], &limited("1.*"), &channel(), &cache).unwrap();

    assert_eq!(lock.pin_server("hello", &["greeting".to_owned()], &[], &channel(), &cache), Ok(true));
    assert_eq!(pinned(&lock, "osx-arm64"), ["greeting 1.0", "hello 1.0"]);
    // A run that asks for the server alone keeps what joined it.
    assert_eq!(lock.pin_server("hello", &[], &[], &channel(), &cache), Ok(false));
}

#[test]
fn a_restore_that_writes_the_lock_again_keeps_its_servers() {
    let root = cache("servers-restored");
    let folder = root.join("shop");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(root.join("log")).unwrap();
    fs::write(root.join("log/composer.json"), r#"{"name": "acme/log", "version": "2.0.0"}"#).unwrap();
    let mut lock = Lock::new(Vec::new());
    lock.pin_server("hello", &[], &[], &channel(), &root.join("conda")).unwrap();
    fs::write(folder.join("sharp.lock"), lock.text().unwrap()).unwrap();

    super::platforms::restore_one(&folder, "log").unwrap();

    let written = Lock::parse(&fs::read_to_string(folder.join("sharp.lock")).unwrap()).unwrap();
    assert_eq!(written.packages.len(), 1);
    assert_eq!(pinned(&written, "linux-64"), ["greeting 1.0", "hello 2.0"]);
}

#[test]
fn an_archive_keeps_its_hash_while_its_address_stays() {
    let mut lock = Lock::new(Vec::new());
    let urls = |url: &str| BTreeMap::from([("linux-64", url.to_owned())]);

    assert_eq!(lock.pin_archive("mercure", &urls("https://example.com/1"), |_| Ok(b"abc".to_vec())), Ok(true));
    let mut lock = Lock::parse(&lock.text().unwrap()).unwrap();
    // What the address holds now moves nothing.
    assert_eq!(lock.pin_archive("mercure", &urls("https://example.com/1"), |_| Ok(b"other".to_vec())), Ok(false));
    assert_eq!(
        lock.archives["mercure"]["linux-64"].sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    assert_eq!(lock.pin_archive("mercure", &urls("https://example.com/2"), |_| Ok(b"other".to_vec())), Ok(true));
}
