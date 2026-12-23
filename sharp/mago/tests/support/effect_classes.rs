//! The standard library, each file as the path a project reads it from in `vendor/` and its code from
//! `sharp/composer/library/`. Every project holds it, so the tests that check `.sharp` files include this module and add
//! the files to every project they build.

// Each test file uses only some of the items below. A library folder or file that does not read is a broken test, so
// it panics with what failed.
#![allow(dead_code, clippy::expect_used)]

use std::path::Path;
use std::sync::LazyLock;

/// A file of the standard library at `path` under `sharp/composer/library/`, named as a project reads it from
/// `vendor/`.
macro_rules! library_file {
    ($path:literal) => {
        (
            concat!("vendor/heyjordanparker/php-sharp-composer/library/", $path),
            include_str!(concat!("../../../composer/library/", $path)),
        )
    };
}

/// The members of a `List`, which every collection call of a project reaches.
pub const LIST_MEMBERS: (&str, &str) = library_file!("Sharp/ListMembers.sharp");

/// What `list.parallel()` gives.
pub const PARALLEL_LIST: (&str, &str) = library_file!("Sharp/ParallelList.sharp");

/// The members of a `Map`, as `LIST_MEMBERS` are a `List`'s.
pub const MAP_MEMBERS: (&str, &str) = library_file!("Sharp/MapMembers.sharp");

/// The members of a `Set`, as `LIST_MEMBERS` are a `List`'s.
pub const SET_MEMBERS: (&str, &str) = library_file!("Sharp/SetMembers.sharp");

/// The lazy operations of an `Iterable`, as `LIST_MEMBERS` are a `List`'s members.
pub const ITERABLE_MEMBERS: (&str, &str) = library_file!("Sharp/IterableMembers.sharp");

/// Every `.sharp` file under `sharp/composer/library/` in path order, each named as a project reads it from `vendor/`,
/// read from disk once per test process.
pub static EFFECT_CLASSES: LazyLock<Vec<(&'static str, &'static str)>> = LazyLock::new(|| {
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|folder| folder.join("composer/library"))
        .find(|folder| folder.is_dir())
        .expect("a folder above the crate holds composer/library");
    let mut files = Vec::new();
    let mut folders = vec![library.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).expect("the library folder reads") {
            let path = entry.expect("the library folder lists its entries").path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|extension| extension == "sharp") {
                files.push(path);
            }
        }
    }
    files.sort();

    files
        .into_iter()
        .map(|path| {
            let relative: Vec<_> = path
                .strip_prefix(&library)
                .expect("a library file is under the library")
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            let name = format!("vendor/heyjordanparker/php-sharp-composer/library/{}", relative.join("/"));
            let code = std::fs::read_to_string(&path).expect("a library file reads");

            (&*Box::leak(name.into_boxed_str()), &*Box::leak(code.into_boxed_str()))
        })
        .collect()
});
