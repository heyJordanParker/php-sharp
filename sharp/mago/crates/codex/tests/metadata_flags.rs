#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::path::Path;

const CODEX_FLAGS: &str = include_str!("../src/metadata/flags.rs");

fn codex_flags() -> BTreeMap<String, u32> {
    CODEX_FLAGS
        .lines()
        .filter_map(|line| {
            let declaration = line.trim().strip_prefix("pub const ")?;
            let (name, rest) = declaration.split_once(": MetadataFlags = MetadataFlags(1 << ")?;
            let bit = rest.strip_suffix(");")?.parse().ok()?;

            Some((name.to_owned(), bit))
        })
        .collect()
}

fn library_flags() -> BTreeMap<String, u32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../composer/library/Sharp/Analysis/Analyzer/Metadata/MetadataFlags.sharp");
    let source = std::fs::read_to_string(&path).expect("the library declares MetadataFlags");

    source
        .lines()
        .filter_map(|line| {
            let declaration = line.trim().strip_prefix("public const int ")?;
            let (name, value) = declaration.split_once(" = ")?;
            let value = value.strip_suffix(';')?;
            let bit = if value == "1" { 0 } else { value.strip_prefix("1 << ")?.parse().ok()? };

            Some((name.to_owned(), bit))
        })
        .collect()
}

#[test]
fn the_library_names_every_flag_the_codex_defines() {
    let codex = codex_flags();

    assert_eq!(codex.len(), 63);
    assert_eq!(library_flags(), codex);
}
