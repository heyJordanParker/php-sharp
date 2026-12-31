//! The runtime's archive as the linker reads it, with nothing in it that a program would hold for no use.
//!
//! The linker leaves out what nothing reaches. Two things in what rustc writes hide from it that nothing does. Each
//! function has its exception table in a section of its own, with no word on whose it is, so the linker keeps every
//! table and what each names. And a panic writes a backtrace when it is asked to, with the functions it finds in
//! the program's debug lines and symbols. A program has neither, so it would only ever write that it knows none.
//!
//! Each function also says how to go back over its frame. A program whose panics end it goes back over none, and only
//! one that shows a trace reads them.

#![expect(clippy::little_endian_bytes, reason = "ELF writes the numbers of this processor's objects so")]

use mago_hash::HashMap;

const HEADER: usize = 60;
const SECTION: usize = 64;
/// ELF's `SHF_LINK_ORDER`: the section stays where the one its header links does.
const WITH_ITS_FUNCTION: u64 = 0x80;
/// The sections a function's code lies in.
const CODE: [&[u8]; 4] = [b".text.unlikely.", b".text.startup.", b".text.hot.", b".text."];
const TABLE: &[u8] = b".gcc_except_table.";
/// The sections that say how to go back over a frame, with those that say what they name.
const FRAMES: [&[u8]; 3] = [b".eh_frame", b".rela.eh_frame", b".gcc_except_table"];
/// The part of rustc's name for the object of a panic that ends the program.
const ENDS: &[u8] = b".panic_abort.";
/// What writes std's backtrace, in the mangling rustc writes, up to the crate's hash and after it. And what asks the
/// unwinder for a function's name, which only a backtrace does.
const TRACES: [[&[u8]; 2]; 2] = [
    [b"_RNvXNvMNtNtCs", b"_3std3sys9backtraceNtB5_13BacktraceLock5printNtB2_16DisplayBacktraceNt"],
    [b"_ZN9libunwind12UnwindCursorI", b"15getFunctionName"],
];
/// A function that answers `Ok(())`, or `false`, on this processor.
const NOTHING: &[u8] =
    if cfg!(target_arch = "aarch64") { &[0x00, 0x00, 0x80, 0x52, 0xc0, 0x03, 0x5f, 0xd6] } else { &[0x31, 0xc0, 0xc3] };

/// Whether a panic ends the program that links the archive, so nothing goes back over a frame of it.
pub(super) fn ends_on_a_panic(archive: &[u8]) -> bool {
    let Ok(archive) = object::read::archive::ArchiveFile::parse(archive) else {
        return false;
    };

    archive.members().flatten().any(|member| member.name().windows(ENDS.len()).any(|part| part == ENDS))
}

/// The archive with each exception table tied to its function, and with a backtrace that writes nothing. Only one whose
/// program `walks` over frames says how to.
pub(super) fn of(mut archive: Vec<u8>, walks: bool) -> Vec<u8> {
    let mut at = 8;
    while let Some(size) = archive.get(at + 48..at + 58).and_then(|size| std::str::from_utf8(size).ok()) {
        let Ok(size) = size.trim_end().parse::<usize>() else {
            break;
        };
        let start = at + HEADER;
        if let Some(member) = archive.get_mut(start..start + size)
            && member.starts_with(b"\x7fELF\x02\x01")
        {
            trim(member, walks);
        }
        at = start + size + size % 2;
    }

    archive
}

fn trim(object: &mut [u8], walks: bool) -> Option<()> {
    let headers = usize::try_from(word(object, 40)?).ok()?;
    let half = |at: usize| Some(usize::from(u16::from_le_bytes(object.get(at..at + 2)?.try_into().ok()?)));
    let (mut count, mut names) = (half(60)?, half(62)?);
    // An object of more sections than a half word counts says so in the first section's header.
    if count == 0 {
        count = usize::try_from(word(object, headers + 32)?).ok()?;
    }
    if names == 0xffff {
        names = small(object, headers + 40)?;
    }
    let names = usize::try_from(word(object, headers + names * SECTION + 24)?).ok()?;
    let mut functions = HashMap::default();
    let mut tables = Vec::new();
    let mut traces = Vec::new();
    let mut frames = Vec::new();
    for section in 0..count {
        let written = object.get(names + small(object, headers + section * SECTION)?..)?;
        let name = &written[..written.iter().position(|byte| *byte == 0)?];
        if !walks && (FRAMES.contains(&name) || name.starts_with(TABLE)) {
            frames.push(section);
        } else if let Some(function) = CODE.iter().find_map(|code| name.strip_prefix(*code)) {
            let is_trace = |[start, part]: &[&[u8]; 2]| {
                function.starts_with(start) && function.windows(part.len()).any(|held| held == *part)
            };
            if TRACES.iter().any(is_trace) {
                traces.push(section);
            }
            functions.insert(function.to_vec(), section);
        } else if let Some(function) = name.strip_prefix(TABLE) {
            tables.push((section, function.to_vec()));
        }
    }
    // The linker passes by a section of no type.
    for section in frames {
        let header = headers + section * SECTION;
        object.get_mut(header + 4..header + 8)?.fill(0);
    }
    for (table, function) in tables {
        let Some(&code) = functions.get(&function) else {
            continue;
        };
        let header = headers + table * SECTION;
        let flags = word(object, header + 8)? | WITH_ITS_FUNCTION;
        object[header + 8..header + 16].copy_from_slice(&flags.to_le_bytes());
        object[header + 40..header + 44].copy_from_slice(&u32::try_from(code).ok()?.to_le_bytes());
    }
    for trace in traces {
        let start = usize::try_from(word(object, headers + trace * SECTION + 24)?).ok()?;
        object.get_mut(start..start + NOTHING.len())?.copy_from_slice(NOTHING);
        // The section that says what its code calls is the next one, and says nothing now.
        let calls = headers + (trace + 1) * SECTION;
        if small(object, calls + 44)? == trace {
            object[calls + 32..calls + 40].fill(0);
        }
    }

    Some(())
}

fn word(object: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(object.get(at..at + 8)?.try_into().ok()?))
}

fn small(object: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(object.get(at..at + 4)?.try_into().ok()?)).ok()
}
