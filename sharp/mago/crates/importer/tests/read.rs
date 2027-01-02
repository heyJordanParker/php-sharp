//! The importer reads a header folder with the libclang the environment names.

#![allow(clippy::expect_used)]

use std::path::Path;
use std::path::PathBuf;

use mago_importer::Kind;
use mago_importer::Library;

fn libclang() -> PathBuf {
    PathBuf::from(std::env::var("SHARP_LIBCLANG").expect("SHARP_LIBCLANG names the libclang this test reads with"))
}

fn library() -> Library {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/headers");

    mago_importer::read(&libclang(), &folder.join("shop.h"), &folder, &[format!("-I{}", folder.display())])
        .expect("the header is read")
}

#[test]
fn it_lists_the_functions_the_header_declares_and_the_one_it_includes() {
    let names: Vec<String> = library().functions.into_iter().map(|function| function.name).collect();

    assert_eq!(names, ["shop_open", "shop_count", "shop_close", "shop_log", "shop_total"]);
}

#[test]
fn it_shows_a_typedef_of_a_struct_by_its_own_name() {
    let library = library();
    let open = &library.functions[0];

    assert_eq!(open.result, Kind::Pointer { to: Box::new(Kind::Record("Shop".to_owned())), constant: false });
    // C's plain `char` is unsigned on arm64 Linux and signed everywhere else.
    let signed = !cfg!(all(target_os = "linux", target_arch = "aarch64"));
    assert_eq!(
        open.parameters[0].kind,
        Kind::Pointer { to: Box::new(Kind::Integer { bytes: 1, signed }), constant: true }
    );
    assert_eq!(open.parameters[1].kind, Kind::Enum("Mode".to_owned()));
}

#[test]
fn it_reads_an_unnamed_struct_and_a_union_under_the_name_a_program_writes() {
    let library = library();
    let names: Vec<(&str, bool, usize)> =
        library.records.iter().map(|record| (record.name.as_str(), record.union, record.fields.len())).collect();

    assert_eq!(names, [("Price", false, 2), ("Box", false, 3), ("number", true, 2)]);
    assert_eq!(
        library.records[0].fields[1].kind,
        Kind::Array { of: Box::new(Kind::Integer { bytes: 1, signed: false }), length: 3 }
    );
}

#[test]
fn it_reads_an_enumeration_with_its_values() {
    let library = library();

    assert_eq!(library.enumerations[0].name, "Mode");
    assert_eq!(library.enumerations[0].constants, [("SHOP_OPEN".to_owned(), 1), ("SHOP_CLOSED".to_owned(), 2)]);
}

#[test]
fn it_marks_a_function_that_ends_with_dots() {
    let library = library();

    assert!(library.functions[3].variadic);
    assert!(!library.functions[0].variadic);
}

#[test]
fn it_leaves_out_what_the_system_declares() {
    let library = library();

    assert!(library.records.iter().all(|record| !record.name.starts_with("__")));
    assert_eq!(library.functions.len(), 5);
}
