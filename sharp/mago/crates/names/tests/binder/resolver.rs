#![allow(clippy::expect_used)]
#![cfg(feature = "serde")]

use std::borrow::Cow;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_syntax::parser::parse_file;

use mago_names::resolver::*;

fn encoded(value: &impl serde::Serialize) -> std::vec::Vec<u8> {
    bincode::serde::encode_to_vec(value, bincode::config::standard()).expect("the value encodes")
}

/// Two resolutions of one program in one process encode to the same bytes, as two runs of `mago compile` must, so a
/// stored analysis depends on its sources alone. Each map a resolution builds draws its own seed where its order
/// follows one.
#[test]
fn two_resolutions_of_one_program_encode_to_the_same_bytes() {
    let code: String = std::iter::once("<?php\n\nnamespace App;\n\n".to_owned())
        .chain((0..40).map(|index| format!("new Part{index}();\n")))
        .collect();
    let file = File::ephemeral(Cow::Borrowed(b"src/Parts.php"), Cow::Owned(code.into_bytes()));
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    let names = || encoded(&NameResolver::new(&arena).resolve(program));

    assert_eq!(names(), names());
}

/// The namespace classes of the same class-likes encode to the same bytes each time they are built, as
/// [`two_resolutions_of_one_program_encode_to_the_same_bytes`] needs of the resolved names.
#[test]
fn the_namespace_classes_of_the_same_class_likes_encode_to_the_same_bytes() {
    let classes = || encoded(&NamespaceClasses::new((0..40).map(|index| (format!("App{index}\\Exception"), false))));

    assert_eq!(classes(), classes());
}
