//! The order the linker puts the runtime's functions and its data in: what most programs use comes first, side by side.
//!
//! Linux gives a program sixteen pages of its file for each one it touches. The runtime has megabytes of code of which a
//! program runs a few tens of kilobytes, so in the order the archive has them, each function takes memory of its own.

use std::path::Path;

use mago_hash::HashMap;
use object::Object;
use object::ObjectSymbol;
use object::SymbolKind;
use object::read::archive::ArchiveFile;

/// The functions and the data, one on each line, which sharp/bin/code-order writes from programs it runs.
const ORDER: &str = include_str!("../../../../../runtime/order.txt");

/// The names these have in the archives, one on each line, in the order of [`ORDER`].
///
/// # Errors
///
/// Returns a message when an archive can't be read.
pub(super) fn of(archives: &[&Path]) -> Result<String, String> {
    let places: HashMap<&str, usize> = ORDER.lines().enumerate().map(|(place, name)| (name, place)).collect();
    let mut found = Vec::new();
    for archive in archives {
        let unread = |why: &dyn std::fmt::Display| format!("{} can't be read: {why}.", archive.display());
        let data = std::fs::read(archive).map_err(|why| unread(&why))?;
        let members = ArchiveFile::parse(&*data).map_err(|why| unread(&why))?;
        for member in members.members() {
            let member = member.and_then(|member| member.data(&*data)).map_err(|why| unread(&why))?;
            // An archive holds more than objects, such as what rustc writes about a crate.
            let Ok(object) = object::File::parse(member) else {
                continue;
            };
            for symbol in object.symbols().filter(|symbol| matches!(symbol.kind(), SymbolKind::Text | SymbolKind::Data))
            {
                if let Ok(name) = symbol.name()
                    && let Some(place) = places.get(plain(name).as_str())
                {
                    found.push((*place, name.to_owned()));
                }
            }
        }
    }
    found.sort_unstable();
    found.dedup();

    Ok(found.into_iter().flat_map(|(_, name)| [name, "\n".to_owned()]).collect())
}

/// The name with no hash of the crate that has it, and with none of the part of it: a build picks both anew.
fn plain(name: &str) -> String {
    let mut rest = name.split(".llvm.").next().unwrap_or(name);
    let mut plain = String::with_capacity(rest.len());
    while let Some((before, after)) = rest.split_once("Cs") {
        let hash = after.find(|letter: char| !letter.is_ascii_alphanumeric()).unwrap_or(after.len());
        plain.push_str(before);
        plain.push_str("Cs");
        rest = if after[hash..].starts_with('_') { &after[hash..] } else { after };
    }
    plain.push_str(rest);

    plain
}
