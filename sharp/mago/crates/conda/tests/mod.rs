#![allow(clippy::unwrap_used)]

use std::path::Path;

/// A channel of this crate's own, whose `hello` 2.0 needs its `greeting`.
fn channel() -> String {
    format!("file://{}", Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/channel").display())
}

#[test]
fn the_newest_version_is_picked_with_what_it_needs_and_installed_from_what_a_lock_keeps() {
    let cache = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();

    let picked = mago_conda::pick(&channel(), "linux-64", &["hello"], cache.path()).unwrap();
    let locked = serde_json::to_string(&picked).unwrap();
    let programs: Vec<mago_conda::Program> = serde_json::from_str(&locked).unwrap();
    mago_conda::install(&programs, "linux-64", folder.path(), cache.path()).unwrap();

    let named = programs.iter().map(|program| (program.name(), program.version())).collect::<Vec<_>>();
    assert_eq!(named, [("greeting", "1.0".to_string()), ("hello", "2.0".to_string())]);
    assert_eq!(std::fs::read_to_string(folder.path().join("bin/hello")).unwrap(), "hello 2.0\n");
    assert_eq!(std::fs::read_to_string(folder.path().join("share/greeting")).unwrap(), "greeting 1.0\n");
    assert!(locked.contains("\"sha256\""), "{locked}");
}

#[test]
fn a_program_the_channel_lacks_is_an_error_that_names_it() {
    let cache = tempfile::tempdir().unwrap();

    let error = mago_conda::pick(&channel(), "linux-64", &["nothing"], cache.path()).unwrap_err().to_string();

    assert!(error.contains("nothing"), "{error}");
}
