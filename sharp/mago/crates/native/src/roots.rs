//! Which functions of a library a program can link: those whose code, and all that code reaches, is there. A library
//! names some code it does not hold, such as a database's, which only an install with that database links.

use mago_hash::HashMap;
use mago_hash::HashSet;
use object::Object;
use object::ObjectSection;
use object::ObjectSymbol;
use object::RelocationTarget;
use object::SectionIndex;
use object::read::File;
use object::read::archive::ArchiveFile;
use rayon::prelude::*;

/// What one object of an archive holds.
struct Member {
    /// The section of each symbol it defines for other objects.
    defines: Vec<(Vec<u8>, usize)>,
    /// Each section, with the sections of the object and the symbols of others that its code names.
    sections: Vec<(Vec<usize>, Vec<Vec<u8>>)>,
}

fn read(bytes: &[u8]) -> object::Result<Member> {
    let file = File::parse(bytes)?;
    let count = file.sections().map(|section| section.index().0 + 1).max().unwrap_or(0);
    let mut sections = vec![(Vec::new(), Vec::new()); count];
    for section in file.sections() {
        let (own, others) = &mut sections[section.index().0];
        for (_, relocation) in section.relocations() {
            let symbol = match relocation.target() {
                RelocationTarget::Symbol(index) => file.symbol_by_index(index)?,
                _ => continue,
            };
            match symbol.section_index() {
                Some(SectionIndex(index)) => own.push(index),
                None if symbol.is_weak() => {}
                None => others.push(symbol.name_bytes()?.to_vec()),
            }
        }
    }
    let defined = file.symbols().filter(|symbol| symbol.is_global() && !symbol.is_undefined());
    let defines = defined
        .map(|symbol| Ok((symbol.name_bytes()?.to_vec(), symbol.section_index().map_or(0, |section| section.0))))
        .collect::<object::Result<_>>()?;

    Ok(Member { defines, sections })
}

/// The functions of `archives` whose names start with `prefix` and that link with those archives alone.
///
/// # Errors
///
/// Returns why an archive can't be read.
pub(crate) fn linkable(archives: &[Vec<u8>], prefix: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let told = |error: object::Error| error.to_string();
    let mut bytes: Vec<&[u8]> = Vec::new();
    for archive in archives {
        for member in ArchiveFile::parse(archive.as_slice()).map_err(told)?.members() {
            bytes.push(member.map_err(told)?.data(archive.as_slice()).map_err(told)?);
        }
    }
    // A member that is no object, as the metadata of a crate, holds no code.
    let members: Vec<Member> = bytes.into_par_iter().filter_map(|bytes| read(bytes).ok()).collect();
    let mut first = Vec::with_capacity(members.len());
    let mut count = 0;
    for member in &members {
        first.push(count);
        count += member.sections.len();
    }
    let mut defined: HashMap<&[u8], usize> = HashMap::default();
    for (member, first) in members.iter().zip(&first) {
        for (name, section) in &member.defines {
            defined.entry(name).or_insert(first + section);
        }
    }
    // From the code that names what is not there, back through all that names that code.
    let mut named_by: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut broken: Vec<usize> = Vec::new();
    for (member, first) in members.iter().zip(&first) {
        for (index, (own, others)) in member.sections.iter().enumerate() {
            let place = first + index;
            for section in own {
                named_by[first + section].push(place);
            }
            for name in others {
                match defined.get(name.as_slice()) {
                    Some(section) => named_by[*section].push(place),
                    None if PROVIDED.contains(&name.as_slice()) => {}
                    None => broken.push(place),
                }
            }
        }
    }
    let mut is_broken: HashSet<usize> = HashSet::default();
    while let Some(place) = broken.pop() {
        if is_broken.insert(place) {
            broken.extend(&named_by[place]);
        }
    }
    let mut found: Vec<Vec<u8>> = defined
        .into_iter()
        .filter(|(name, section)| name.starts_with(prefix) && !is_broken.contains(section))
        .map(|(name, _)| name.to_vec())
        .collect();
    found.sort_unstable();

    Ok(found)
}

/// The symbols the linker itself gives a program.
const PROVIDED: &[&[u8]] = &[
    b"_GLOBAL_OFFSET_TABLE_",
    b"_DYNAMIC",
    b"__ehdr_start",
    b"__executable_start",
    b"__dso_handle",
    b"__eh_frame_start",
    b"__eh_frame_end",
    b"__eh_frame_hdr_start",
    b"__eh_frame_hdr_end",
    b"__init_array_start",
    b"__init_array_end",
    b"__fini_array_start",
    b"__fini_array_end",
    b"__preinit_array_start",
    b"__preinit_array_end",
    b"__bss_start",
    b"_edata",
    b"_end",
    b"_etext",
    b"edata",
    b"end",
    b"etext",
    b"_init",
    b"_fini",
    b"main",
];
