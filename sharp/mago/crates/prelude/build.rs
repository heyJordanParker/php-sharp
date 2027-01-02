//! Builds the prelude from the stubs in `assets` and writes its encoding to `prelude.bin` in `OUT_DIR`, which the
//! library embeds as `ENCODED`, and the class-likes, scans and function-likes of its codebase as one part to
//! `prelude-entries.bin`, which `Prelude::entries` decodes, with the words of both as an image to `prelude-words.bin`. It
//! includes the library's own `Prelude` and analysis, so the build encodes the one definition the library decodes, and
//! this is the one build script that builds the prelude.

#[path = "src/build.rs"]
mod build;
#[path = "src/prelude.rs"]
mod prelude;

use std::io;
use std::path::Path;

use bincode::config::standard;
use mago_codex::metadata::encode_embedded_part;
use mago_word::Word;

use prelude::Prelude;

fn main() -> io::Result<()> {
    for source in ["assets", "src/build.rs", "src/prelude.rs", "build.rs"] {
        println!("cargo:rerun-if-changed={source}");
    }

    let out_dir =
        std::env::var("OUT_DIR").map_err(|_| io::Error::other("cargo set no OUT_DIR for the build script"))?;

    // The analysis runs on a thread with a 36 MiB stack, the stack the prelude has always been built on.
    let (encoded, entries, count, image) = std::thread::Builder::new()
        .stack_size(36 * 1024 * 1024)
        .name("prelude_builder".into())
        .spawn(|| {
            let prelude = build::build_prelude_internal();
            let entries = prelude.metadata.clone().split_off_shared_entries();

            // The entries' words come first, so their indexes are the same without the rest of the prelude's.
            let encoded_entries = || encode_embedded_part(&entries).map_err(io::Error::other);
            let (entries, own) = Word::with_indexes(encoded_entries);
            let (rest, words) = Word::with_indexes(|| {
                encoded_entries()?;
                bincode::serde::encode_to_vec(&prelude, standard()).map_err(io::Error::other)
            });
            rest?;

            Ok::<_, io::Error>((
                bincode::serde::encode_to_vec(&prelude, standard()).map_err(io::Error::other)?,
                entries?,
                own.len(),
                mago_word::image::encode(&words),
            ))
        })?
        .join()
        .map_err(|_| io::Error::other("the thread that builds the prelude panicked"))??;

    std::fs::write(Path::new(&out_dir).join("prelude.bin"), encoded)?;
    std::fs::write(Path::new(&out_dir).join("prelude-entries.bin"), entries)?;
    std::fs::write(Path::new(&out_dir).join("prelude-words.bin"), image)?;
    println!("cargo:rustc-env=PRELUDE_ENTRY_WORDS={count}");

    Ok(())
}
