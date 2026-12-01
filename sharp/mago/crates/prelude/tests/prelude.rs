//! The prelude's encoding, through the crate's public API: its own dev-dependency turns on `build` and `serde`.

use std::borrow::Cow;

use bincode::config::standard;

use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::file::File;
use mago_database::file::FileType;
use mago_prelude::Prelude;

#[test]
#[allow(clippy::expect_used)]
fn the_database_decodes_alone_as_it_decodes_with_the_whole_prelude() {
    let mut prelude = Prelude::default();
    prelude.database.add(File::new(
        Cow::Borrowed(b"stubs/core.php"),
        FileType::Builtin,
        None,
        Cow::Borrowed(b"<?php\nfunction strlen(string $string): int {}\n"),
    ));
    let bytes = bincode::serde::encode_to_vec(&prelude, standard()).expect("the prelude encodes");

    let files = |database: &Database<'static>| {
        database.files().map(|file| (file.name.clone(), file.contents().to_vec())).collect::<Vec<_>>()
    };
    let whole = Prelude::decode(&bytes).expect("the whole prelude decodes");
    let alone = Prelude::decode_database(&bytes).expect("the database decodes alone");

    assert_eq!(files(&alone), files(&whole.database));
    assert_eq!(files(&alone).len(), 1);
}
