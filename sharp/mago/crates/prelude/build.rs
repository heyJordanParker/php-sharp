//! Builds the prelude from the stubs in `assets` and writes its encoding to `prelude.bin` in `OUT_DIR`, which the
//! library embeds as `ENCODED`, and the class-likes, scans and function-likes of its codebase as one part to
//! `prelude-entries.bin`, which the library embeds as `ENCODED_ENTRIES`, and each constant with its type to
//! `prelude-constants.bin`, which it embeds as `ENCODED_CONSTANTS`. It includes the library's own `Prelude` and
//! analysis, so the build encodes the one definition the library decodes, and this is the one build script that builds
//! the prelude.

#[path = "src/build.rs"]
mod build;
#[path = "src/prelude.rs"]
mod prelude;

use std::io;
use std::path::Path;

use bincode::config::standard;
use mago_codex::metadata::encode_part;

use prelude::Prelude;

fn main() -> io::Result<()> {
    for source in ["assets", "src/build.rs", "src/prelude.rs", "build.rs"] {
        println!("cargo:rerun-if-changed={source}");
    }

    let out_dir =
        std::env::var("OUT_DIR").map_err(|_| io::Error::other("cargo set no OUT_DIR for the build script"))?;

    // The analysis runs on a thread with a 36 MiB stack, the stack the prelude has always been built on.
    let (encoded, entries, constants) = std::thread::Builder::new()
        .stack_size(36 * 1024 * 1024)
        .name("prelude_builder".into())
        .spawn(|| {
            let prelude = build::build_prelude_internal();
            let entries = prelude.metadata.clone().split_off_shared_entries();
            // A constant no class holds has a type from its declaration or from its value.
            let constants: Vec<_> = prelude
                .metadata
                .constants
                .iter()
                .filter_map(|(name, constant)| {
                    let declared = constant.type_metadata.as_ref().map(|one| &one.type_union);

                    Some((*name, declared.or(constant.inferred_type.as_ref())?))
                })
                .collect();

            Ok::<_, io::Error>((
                bincode::serde::encode_to_vec(&prelude, standard()).map_err(io::Error::other)?,
                encode_part(&entries).map_err(io::Error::other)?,
                encode_part(&constants).map_err(io::Error::other)?,
            ))
        })?
        .join()
        .map_err(|_| io::Error::other("the thread that builds the prelude panicked"))??;

    std::fs::write(Path::new(&out_dir).join("prelude.bin"), encoded)?;
    std::fs::write(Path::new(&out_dir).join("prelude-entries.bin"), entries)?;
    std::fs::write(Path::new(&out_dir).join("prelude-constants.bin"), constants)
}
