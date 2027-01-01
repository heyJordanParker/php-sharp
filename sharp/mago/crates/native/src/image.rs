//! Links a program for Linux onto an image of the runtime. The image is an executable lld links once, which holds all
//! of the runtime and calls the program's `main` through a slot. A build copies it and lays the program's objects after
//! it, so its time follows from the program alone and not from the runtime, which is many times its size.
//!
//! It knows what the objects of this compiler hold and nothing more. Anything else is an error, and its caller then
//! links with lld, which gives the same program.

#![allow(clippy::little_endian_bytes, reason = "the bytes of an executable for x86-64 are little-endian")]

use std::collections::BTreeMap;
use std::ffi::CString;
use std::fs::File;
use std::io::Read;
use std::ops::Range;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::FileExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::path::PathBuf;

use mago_hash::HashMap;
use mago_hash::HashSet;
use memmap2::Mmap;
use object::LittleEndian;
use object::elf;
use object::pod::bytes_of;
use object::pod::slice_from_all_bytes;
use object::read::elf::ElfFile64;
use object::read::elf::FileHeader;
use object::read::elf::ProgramHeader;
use object::read::elf::SectionHeader;
use object::read::elf::Sym;

use crate::llvm::Object;

/// The address of the image's first byte, as lld lays out a static executable. The address of each byte of the program
/// is this far from its place in the file, as older kernels find the table of segments by.
const BASE: u64 = 0x20_0000;
const PAGE: u64 = 0x1000;

/// The type of the section in which LLVM lists the functions whose address matters.
const ADDRESS_SIGNIFICANCE: u32 = 0x6fff_4c03;

/// The slot of the image that holds the address of the program's `main`.
pub(crate) const SLOT: &str = "sharp_program";

/// The functions of C that LLVM may call for an operation, which the image holds beside the runtime's own.
pub(crate) const CALLED: &[&str] = &[
    "calloc",
    "free",
    "malloc",
    "realloc",
    "memcpy",
    "memmove",
    "memset",
    "memcmp",
    "bcmp",
    "strlen",
    "fmod",
    "pow",
    "sqrt",
    "floor",
    "ceil",
    "round",
    "trunc",
    "rint",
    "nearbyint",
    "exp",
    "exp2",
    "log",
    "log2",
    "log10",
    "sin",
    "cos",
    "fmin",
    "fmax",
    "fabs",
    "__tls_get_addr",
];

type Header = elf::FileHeader64<LittleEndian>;
type Segment = elf::ProgramHeader64<LittleEndian>;
type Section = elf::SectionHeader64<LittleEndian>;
type Symbol = elf::Sym64<LittleEndian>;
type Relocation = elf::Rela64<LittleEndian>;

const LE: LittleEndian = LittleEndian;

fn up(value: u64, to: u64) -> u64 {
    value.next_multiple_of(to.max(1))
}

/// The image's file, and where each thing a link asks of an image is in it.
#[derive(Debug)]
struct Image {
    file: File,
    bytes: Mmap,
    header: Header,
    segments: Vec<Segment>,
    /// The sections that are loaded, which come first.
    sections: Vec<Section>,
    section_names: Range<usize>,
    symbols: Range<usize>,
    first_global: u32,
    names: Range<usize>,
    /// Where the loaded bytes end in the file, and in memory.
    ends: u64,
    ends_in_memory: u64,
}

impl Image {
    fn read(path: &Path) -> Result<Self, String> {
        let refused = |message: &str| format!("the runtime's image {message}");
        let file = File::open(path).map_err(|error| error.to_string())?;
        // SAFETY: nothing writes an image's file once it has its name.
        let bytes = unsafe { Mmap::map(&file) }.map_err(|error| error.to_string())?;
        let data: &[u8] = &bytes;
        let header = *Header::parse(data).map_err(|error| error.to_string())?;
        let segments = header.program_headers(LE, data).map_err(|error| error.to_string())?.to_vec();
        let table = header.sections(LE, data).map_err(|error| error.to_string())?;
        let loaded = |section: &&Section| section.sh_flags(LE) & u64::from(elf::SHF_ALLOC) != 0;
        let all: Vec<&Section> = table.iter().collect();
        let count = 1 + all.iter().skip(1).take_while(|section| loaded(section)).count();
        if all.iter().skip(count).any(loaded) {
            return Err(refused("holds a loaded section after others"));
        }
        let held = |kind: u32| all.iter().find(|section| section.sh_type(LE) == kind).copied();
        let symbols = held(elf::SHT_SYMTAB).ok_or_else(|| refused("has no symbols"))?;
        let names = all.get(symbols.sh_link(LE) as usize).ok_or_else(|| refused("has no names"))?;
        let section_names = all.get(header.e_shstrndx(LE) as usize).ok_or_else(|| refused("names no section"))?;
        let of = |section: &Section| {
            let (from, length) = section.file_range(LE).ok_or_else(|| refused("has a section with no bytes"))?;
            let range = from as usize..(from + length) as usize;

            data.get(range.clone()).map(|_| range).ok_or_else(|| refused("is cut off"))
        };
        let loads = || segments.iter().filter(|segment| segment.p_type(LE) == elf::PT_LOAD);
        if loads().next().is_none_or(|first| first.p_vaddr(LE) != BASE || first.p_offset(LE) != 0) {
            return Err(refused("starts at another address"));
        }

        Ok(Self {
            symbols: of(symbols)?,
            first_global: symbols.sh_info(LE),
            names: of(names)?,
            section_names: of(section_names)?,
            sections: all[..count].iter().map(|section| **section).collect(),
            ends: loads().map(|load| load.p_offset(LE) + load.p_filesz(LE)).max().unwrap_or_default(),
            ends_in_memory: loads().map(|load| load.p_vaddr(LE) + load.p_memsz(LE)).max().unwrap_or_default(),
            header,
            segments,
            file,
            bytes,
        })
    }

    fn section_names(&self) -> &[u8] {
        &self.bytes[self.section_names.clone()]
    }

    fn symbols(&self) -> &[u8] {
        &self.bytes[self.symbols.clone()]
    }

    fn names(&self) -> &[u8] {
        &self.bytes[self.names.clone()]
    }

    /// How many bytes of the file an executable starts with: whole pages, which a filesystem that shares the bytes of a
    /// copy takes without reading them.
    fn end(&self) -> u64 {
        up(self.symbols.end as u64, PAGE)
    }

    /// Where the byte at `address` is in the file.
    fn place(&self, address: u64) -> Option<usize> {
        self.segments.iter().filter(|segment| segment.p_type(LE) == elf::PT_LOAD).find_map(|load| {
            let within = address.checked_sub(load.p_vaddr(LE))?;

            (within < load.p_filesz(LE)).then(|| (load.p_offset(LE) + within) as usize)
        })
    }

    /// How far a thread's variable is from the thread's pointer, by its place in the image's block of them.
    fn thread_offset(&self, place: u64) -> Option<i64> {
        let block = self.segments.iter().find(|segment| segment.p_type(LE) == elf::PT_TLS)?;

        i64::try_from(place).ok()?.checked_sub_unsigned(up(block.p_memsz(LE), block.p_align(LE)))
    }
}

/// An image that is read, with a copy of it that becomes the executable. None of it follows from the program, so a build
/// has it ready before it knows what changed.
#[derive(Debug)]
pub(crate) struct Ready {
    image: Image,
    exported: Exported,
    copy: std::io::Result<Copied>,
}

/// The start of an executable, in the folder it goes to. It has no name there until it is whole, so a build that is
/// stopped leaves nothing of it.
#[derive(Debug)]
struct Copied {
    file: File,
    /// Its name, where the filesystem has no file without one.
    path: Option<PathBuf>,
}

impl Ready {
    pub(crate) fn read(image: &Path, executable: &Path) -> Result<Self, String> {
        let exported = Exported::read(&exports(image))?;
        let image = Image::read(image)?;
        let copy = Copied::of(&image, executable);

        Ok(Self { image, exported, copy })
    }
}

impl Copied {
    fn of(image: &Image, executable: &Path) -> std::io::Result<Self> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).mode(0o755);
        let folder = executable.parent().unwrap_or(Path::new("."));
        let copied = match options.clone().custom_flags(libc::O_TMPFILE).open(folder) {
            Ok(file) => Self { file, path: None },
            Err(_) => {
                let path = partial(executable);

                Self { file: options.create(true).truncate(true).open(&path)?, path: Some(path) }
            }
        };
        std::io::copy(&mut (&image.file).take(image.end()), &mut &copied.file)?;

        Ok(copied)
    }

    /// Gives the file the name `executable`, also where a program of that name runs, which keeps its own file.
    fn named(mut self, executable: &Path) -> std::io::Result<()> {
        let partial = match self.path.take() {
            Some(path) => path,
            None => {
                let path = partial(executable);
                let _ = std::fs::remove_file(&path);
                let held = CString::new(format!("/proc/self/fd/{}", self.file.as_raw_fd()))?;
                let name = CString::new(path.as_os_str().as_bytes())?;
                let (here, follows) = (libc::AT_FDCWD, libc::AT_SYMLINK_FOLLOW);
                // SAFETY: both paths end in a zero and live until the call returns.
                if unsafe { libc::linkat(here, held.as_ptr(), here, name.as_ptr(), follows) } != 0 {
                    return Err(std::io::Error::last_os_error());
                }

                path
            }
        };

        std::fs::rename(&partial, executable).inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })
    }
}

/// The name an executable has until it takes its own.
fn partial(executable: &Path) -> PathBuf {
    executable.with_extension(format!("{}.partial", std::process::id()))
}

impl Drop for Copied {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The path of what [`export`] says of the image at `image`.
pub(crate) fn exports(image: &Path) -> PathBuf {
    image.with_extension("symbols")
}

/// The symbols of an image that a program may ask for, which are few of all it has.
#[derive(Debug, Default)]
struct Exported {
    /// The address of each, or its place among a thread's variables, and whether it is one of them.
    symbols: HashMap<Vec<u8>, (u64, bool)>,
}

impl Exported {
    fn read(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let cut = || "the symbols of the runtime's image are cut off".to_owned();
        let mut symbols = HashMap::default();
        let mut rest = bytes.as_slice();
        while let Some((place, after)) = rest.split_first_chunk::<8>() {
            let (is_of_a_thread, after) = after.split_first().ok_or_else(cut)?;
            let length = after.iter().position(|byte| *byte == 0).ok_or_else(cut)?;
            symbols.insert(after[..length].to_vec(), (u64::from_le_bytes(*place), *is_of_a_thread != 0));
            rest = &after[length + 1..];
        }

        Ok(Self { symbols })
    }
}

/// What the image at `path` has of the `names` and of the slot for a program's `main`, each as [`Exported::read`] reads
/// it: its place, whether that is among a thread's variables, and its name up to a zero.
pub(crate) fn export(path: &Path, names: &HashSet<Vec<u8>>) -> Result<Vec<u8>, String> {
    let image = Image::read(path)?;
    let symbols =
        slice_from_all_bytes::<Symbol>(image.symbols()).map_err(|()| "the image's symbols are cut off".to_owned())?;
    let mut found = HashSet::default();
    let mut written = Vec::new();
    // lld writes a hidden symbol as a local one, and a symbol of one object alone may have the name of another's.
    let (local, global) = symbols.split_at_checked(image.first_global as usize).unwrap_or((symbols, &[]));
    for symbol in global.iter().chain(local) {
        if symbol.st_shndx(LE) == elf::SHN_UNDEF || symbol.st_name(LE) == 0 {
            continue;
        }
        let from = image.names().get(symbol.st_name(LE) as usize..).unwrap_or_default();
        let name = from.split(|byte| *byte == 0).next().unwrap_or_default();
        let is_hidden = symbol.st_visibility() == elf::STV_HIDDEN;
        if (names.contains(name) || name == SLOT.as_bytes())
            && (symbol.st_bind() != elf::STB_LOCAL || is_hidden)
            && found.insert(name.to_vec())
        {
            written.extend(symbol.st_value(LE).to_le_bytes());
            written.push(u8::from(symbol.st_type() == elf::STT_TLS));
            written.extend(name);
            written.push(0);
        }
    }

    Ok(written)
}

/// Writes the image at `path` again with its names and then its symbols right behind what is loaded, so an executable
/// holds them where the image does, and adds its own after them. Each is a local one, which a table lists first, since
/// nothing links to an executable.
pub(crate) fn settle(path: &Path) -> Result<(), String> {
    let image = Image::read(path)?;
    let mut symbols = slice_from_all_bytes::<Symbol>(image.symbols())
        .map_err(|()| "the image's symbols are cut off".to_owned())?
        .to_vec();
    for symbol in &mut symbols {
        symbol.st_info = symbol.st_type();
    }
    let mut bytes = image.bytes[..image.ends as usize].to_vec();
    let names_at = bytes.len() as u64;
    bytes.extend(image.names());
    bytes.resize(up(bytes.len() as u64, 8) as usize, 0);
    let symbols_at = bytes.len() as u64;
    bytes.extend(symbols.iter().flat_map(|symbol| bytes_of(symbol).to_vec()));
    let symbols_size = bytes.len() as u64 - symbols_at;
    bytes.resize(up(bytes.len() as u64, PAGE) as usize, 0);

    let mut sections = image.sections.clone();
    let mut section_names = image.section_names().to_vec();
    let link = sections.len() as u32 + 1;
    let of_symbols = (symbols_at, symbols_size, symbols.len() as u32);
    sections.extend(name_sections(&mut section_names, link, of_symbols, (names_at, image.names().len() as u64)));
    let title = titled(&mut section_names, b".shstrtab");
    let names_of_sections = (0, bytes.len() as u64, section_names.len() as u64);
    sections.push(section((title, elf::SHT_STRTAB, 0), names_of_sections, (0, 0, 1, 0)));
    bytes.extend(&section_names);
    bytes.resize(up(bytes.len() as u64, 8) as usize, 0);

    let mut header = image.header;
    header.e_shoff.set(LE, bytes.len() as u64);
    header.e_shnum.set(LE, sections.len() as u16);
    header.e_shstrndx.set(LE, sections.len() as u16 - 1);
    bytes[..size_of::<Header>()].copy_from_slice(bytes_of(&header));
    bytes.extend(sections.iter().flat_map(|section| bytes_of(section).to_vec()));
    // The file is mapped until here.
    drop(image);

    std::fs::write(path, bytes).map_err(|error| error.to_string())
}

/// Adds `name` to the names of the sections, and gives its place.
fn titled(section_names: &mut Vec<u8>, name: &[u8]) -> u32 {
    let at = section_names.len() as u32;
    section_names.extend(name);
    section_names.push(0);

    at
}

/// The sections of the symbols, which lie at a place, take a size and are so many, and of their names, which are the
/// section numbered `link`.
fn name_sections(
    section_names: &mut Vec<u8>,
    link: u32,
    (symbols_at, symbols_size, count): (u64, u64, u32),
    (names_at, names_size): (u64, u64),
) -> [Section; 2] {
    let table = (titled(section_names, b".symtab"), elf::SHT_SYMTAB, 0);
    let names = (titled(section_names, b".strtab"), elf::SHT_STRTAB, 0);

    [
        section(table, (0, symbols_at, symbols_size), (link, count, 8, size_of::<Symbol>() as u64)),
        section(names, (0, names_at, names_size), (0, 0, 1, 0)),
    ]
}

/// Where a section of an object goes.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Constants,
    Frames,
    Code,
    Data,
    /// The place among the sections that no memory holds, such as the lines of the code.
    Aside(usize),
}

/// One section of the output, as the sections of the objects fill it.
struct Output {
    name: Vec<u8>,
    bytes: Vec<u8>,
    align: u64,
    address: u64,
}

/// An object of the program.
struct Part<'data> {
    data: &'data [u8],
    sections: Vec<&'data Section>,
    symbols: &'data [Symbol],
    names: &'data [u8],
    /// Each section's place: which output, and how far into it.
    places: Vec<Option<(Kind, u64)>>,
}

impl<'data> Part<'data> {
    fn read(data: &'data [u8]) -> Result<Self, String> {
        let file = ElfFile64::<LittleEndian>::parse(data).map_err(|error| error.to_string())?;
        let sections: Vec<&Section> = file.elf_section_table().iter().collect();
        let table = sections.iter().find(|section| section.sh_type(LE) == elf::SHT_SYMTAB).copied();
        let (symbols, names) = match table {
            Some(table) => {
                let bytes = table.data(LE, data).map_err(|error| error.to_string())?;
                let names = sections.get(table.sh_link(LE) as usize).ok_or("an object has no names")?;
                let symbols = slice_from_all_bytes::<Symbol>(bytes).map_err(|()| "an object's symbols are cut off")?;

                (symbols, names.data(LE, data).map_err(|error| error.to_string())?)
            }
            None => (&[][..], &[][..]),
        };
        let places = vec![None; sections.len()];

        Ok(Self { data, sections, symbols, names, places })
    }

    fn name(&self, symbol: &Symbol) -> &'data [u8] {
        let from = self.names.get(symbol.st_name(LE) as usize..).unwrap_or_default();

        from.split(|byte| *byte == 0).next().unwrap_or_default()
    }
}

/// Everything a program adds to the image.
struct Program<'data> {
    parts: Vec<Part<'data>>,
    /// [`Kind::Constants`], [`Kind::Frames`], [`Kind::Code`] and [`Kind::Data`], in that order.
    loaded: [Output; 4],
    aside: Vec<Output>,
    /// The address of each symbol the objects define for each other.
    defined: HashMap<&'data [u8], u64>,
    /// The slot of each address the code loads from memory.
    slots: BTreeMap<u64, u64>,
}

const LOADED: [(Kind, &[u8]); 4] =
    [(Kind::Constants, b".rodata"), (Kind::Frames, b".eh_frame"), (Kind::Code, b".text"), (Kind::Data, b".data")];

fn loaded_index(kind: Kind) -> usize {
    match kind {
        Kind::Constants => 0,
        Kind::Frames => 1,
        Kind::Code => 2,
        Kind::Data | Kind::Aside(_) => 3,
    }
}

impl<'data> Program<'data> {
    /// Lays the sections of the objects one after the other.
    fn read(objects: &'data [Object]) -> Result<Self, String> {
        let output = |name: &[u8]| Output { name: name.to_vec(), bytes: Vec::new(), align: 16, address: 0 };
        let mut loaded = LOADED.map(|(_, name)| output(name));
        let mut aside: Vec<Output> = Vec::new();
        let mut parts = objects.iter().map(|object| Part::read(&object.bytes)).collect::<Result<Vec<_>, _>>()?;
        for part in &mut parts {
            let names = part
                .sections
                .get(Header::parse(part.data).map_err(|error| error.to_string())?.e_shstrndx(LE) as usize)
                .ok_or("an object names no section")?
                .data(LE, part.data)
                .map_err(|error| error.to_string())?;
            for (index, section) in part.sections.iter().enumerate() {
                let from = names.get(section.sh_name(LE) as usize..).unwrap_or_default();
                let name = from.split(|byte| *byte == 0).next().unwrap_or_default();
                let flags = section.sh_flags(LE) as u32;
                let kind = match section.sh_type(LE) {
                    elf::SHT_PROGBITS | elf::SHT_NOBITS | elf::SHT_X86_64_UNWIND => {
                        if flags & elf::SHF_TLS != 0 {
                            return Err("an object holds a variable of each thread".to_owned());
                        }
                        if flags & elf::SHF_ALLOC == 0 {
                            if !name.starts_with(b".debug_") {
                                continue;
                            }
                            let at = aside.iter().position(|held| held.name == name).unwrap_or_else(|| {
                                aside.push(Output { align: 1, ..output(name) });

                                aside.len() - 1
                            });

                            Kind::Aside(at)
                        } else if name == b".eh_frame" {
                            Kind::Frames
                        } else if flags & elf::SHF_EXECINSTR != 0 {
                            Kind::Code
                        } else if flags & elf::SHF_WRITE != 0 {
                            Kind::Data
                        } else {
                            Kind::Constants
                        }
                    }
                    elf::SHT_NULL
                    | elf::SHT_SYMTAB
                    | elf::SHT_STRTAB
                    | elf::SHT_RELA
                    | elf::SHT_NOTE
                    | ADDRESS_SIGNIFICANCE => continue,
                    other => return Err(format!("an object holds a section of the type {other:#x}")),
                };
                let out = match kind {
                    Kind::Aside(at) => &mut aside[at],
                    kind => &mut loaded[loaded_index(kind)],
                };
                let align = section.sh_addralign(LE).max(1);
                let at = up(out.bytes.len() as u64, align);
                out.align = out.align.max(align);
                let filler = if kind == Kind::Code { 0xcc } else { 0 };
                out.bytes.resize(at as usize, filler);
                if section.sh_type(LE) == elf::SHT_NOBITS {
                    out.bytes.resize((at + section.sh_size(LE)) as usize, 0);
                } else {
                    out.bytes.extend(section.data(LE, part.data).map_err(|error| error.to_string())?);
                }
                part.places[index] = Some((kind, at));
            }
        }

        Ok(Self { parts, loaded, aside, defined: HashMap::default(), slots: BTreeMap::new() })
    }

    fn output(&self, kind: Kind) -> &Output {
        match kind {
            Kind::Aside(at) => &self.aside[at],
            kind => &self.loaded[loaded_index(kind)],
        }
    }

    /// The functions and the data that have a symbol, each with its object and where it goes.
    fn named(&self) -> impl Iterator<Item = (&Part<'data>, &'data Symbol, Kind)> {
        self.parts.iter().flat_map(|part| {
            let listed = part.symbols.iter().filter(|held| matches!(held.st_type(), elf::STT_FUNC | elf::STT_OBJECT));

            listed.filter_map(move |symbol| {
                let (kind, _) = part.places.get(symbol.st_shndx(LE) as usize).copied().flatten()?;

                Some((part, symbol, kind))
            })
        })
    }

    /// The address of a symbol that the object it stands in defines.
    fn own(&self, part: &Part<'data>, symbol: &Symbol) -> Option<u64> {
        let index = symbol.st_shndx(LE);
        if index == elf::SHN_ABS {
            return Some(symbol.st_value(LE));
        }
        let (kind, at) = part.places.get(index as usize).copied().flatten()?;

        Some(self.output(kind).address + at + symbol.st_value(LE))
    }

    /// Collects what each object defines for the others. Of a literal that several hold, the first is the one all use.
    fn define(&mut self) -> Result<(), String> {
        let mut defined: HashMap<&'data [u8], (u64, bool)> = HashMap::default();
        for part in &self.parts {
            for symbol in part.symbols {
                if symbol.st_bind() == elf::STB_LOCAL || symbol.st_shndx(LE) == elf::SHN_UNDEF {
                    continue;
                }
                let weak = symbol.st_bind() == elf::STB_WEAK;
                let name = part.name(symbol);
                let address = self.own(part, symbol).ok_or("a symbol stands in no section")?;
                match defined.get(name) {
                    Some((_, false)) if !weak => {
                        return Err(format!("{} is defined twice", String::from_utf8_lossy(name)));
                    }
                    Some((_, was_weak)) if weak || !was_weak => {}
                    _ => {
                        defined.insert(name, (address, weak));
                    }
                }
            }
        }
        self.defined = defined.into_iter().map(|(name, (address, _))| (name, address)).collect();

        Ok(())
    }
}

fn write_i32(bytes: &mut [u8], at: usize, value: i64) -> Result<(), String> {
    let value = i32::try_from(value).map_err(|_| "an address is out of reach")?;
    let held = bytes.get_mut(at..at + 4).ok_or("a relocation stands outside its section")?;
    held.copy_from_slice(&value.to_le_bytes());

    Ok(())
}

/// Where a symbol is: at an address, or among the variables of each thread.
#[derive(Clone, Copy)]
enum Found {
    At(u64),
    Thread(i64),
}

/// Writes every address of `program` into its bytes. The slots its code loads addresses from follow its data.
fn relocate(program: &mut Program<'_>, image: &Image, exported: &Exported) -> Result<(), String> {
    let found = |program: &Program<'_>, part: &Part<'_>, symbol: &Symbol| -> Result<Found, String> {
        if symbol.st_shndx(LE) != elf::SHN_UNDEF && symbol.st_bind() == elf::STB_LOCAL {
            return program.own(part, symbol).map(Found::At).ok_or_else(|| "a symbol stands in no section".to_owned());
        }
        let name = part.name(symbol);
        if let Some(address) = program.defined.get(name) {
            return Ok(Found::At(*address));
        }
        match exported.symbols.get(name) {
            Some((address, false)) => Ok(Found::At(*address)),
            Some((place, true)) => image
                .thread_offset(*place)
                .map(Found::Thread)
                .ok_or_else(|| "the image holds no variable of a thread".to_owned()),
            None => Err(format!("the image holds no {}", String::from_utf8_lossy(name))),
        }
    };
    // The slots come after the data, whose length every other address is counted without.
    let data = loaded_index(Kind::Data);
    let slots_at = program.loaded[data].address + up(program.loaded[data].bytes.len() as u64, 8);
    let mut slots: BTreeMap<u64, u64> = BTreeMap::new();
    for index in 0..program.parts.len() {
        for section in program.parts[index].sections.clone() {
            if section.sh_type(LE) != elf::SHT_RELA {
                continue;
            }
            let part = &program.parts[index];
            let Some((kind, base)) = part.places.get(section.sh_info(LE) as usize).copied().flatten() else {
                continue;
            };
            let relocations = section.data(LE, part.data).map_err(|error| error.to_string())?;
            let relocations =
                slice_from_all_bytes::<Relocation>(relocations).map_err(|()| "an object's relocations are cut off")?;
            let address = program.output(kind).address;
            let mut bytes = match kind {
                Kind::Aside(at) => std::mem::take(&mut program.aside[at].bytes),
                kind => std::mem::take(&mut program.loaded[loaded_index(kind)].bytes),
            };
            let part = &program.parts[index];
            let mut left = relocations.iter();
            while let Some(relocation) = left.next() {
                let at = (base + relocation.r_offset.get(LE)) as usize;
                let place = (address + at as u64) as i64;
                let addend = relocation.r_addend.get(LE);
                let symbol =
                    part.symbols.get(relocation.r_sym(LE, false) as usize).ok_or("a relocation names nothing")?;
                let kind = relocation.r_type(LE, false);
                let target = found(program, part, symbol)?;
                match (kind, target) {
                    (elf::R_X86_64_64, Found::At(target)) => {
                        let held = bytes.get_mut(at..at + 8).ok_or("a relocation stands outside its section")?;
                        held.copy_from_slice(&target.wrapping_add_signed(addend).to_le_bytes());
                    }
                    (elf::R_X86_64_PC32 | elf::R_X86_64_PLT32, Found::At(target)) => {
                        write_i32(&mut bytes, at, target as i64 + addend - place)?;
                    }
                    (elf::R_X86_64_32 | elf::R_X86_64_32S, Found::At(target)) => {
                        write_i32(&mut bytes, at, target as i64 + addend)?;
                    }
                    (
                        elf::R_X86_64_GOTPCREL | elf::R_X86_64_GOTPCRELX | elf::R_X86_64_REX_GOTPCRELX,
                        Found::At(target),
                    ) => {
                        let next = slots_at + 8 * slots.len() as u64;
                        let slot = *slots.entry(target).or_insert(next);
                        write_i32(&mut bytes, at, slot as i64 + addend - place)?;
                    }
                    (elf::R_X86_64_TPOFF32, Found::Thread(offset)) => write_i32(&mut bytes, at, offset + addend)?,
                    // The call that finds a variable of the thread becomes a count from the thread's pointer, as the
                    // platform's ABI writes it for an executable.
                    (elf::R_X86_64_TLSGD, Found::Thread(offset)) => {
                        let start = at.checked_sub(4).ok_or("a thread's variable is read at no place")?;
                        let held = bytes.get_mut(start..start + 12).and_then(|held| held.first_chunk_mut::<12>());
                        let held = held.ok_or("a thread's variable is read at no place")?;
                        let [0x66, 0x48, 0x8d, 0x3d, _, _, _, _, 0x66, 0x66, 0x48, 0xe8] = held else {
                            return Err("a thread's variable is read in an unknown way".to_owned());
                        };
                        *held = [0x64, 0x48, 0x8b, 0x04, 0x25, 0, 0, 0, 0, 0x48, 0x8d, 0x80];
                        write_i32(&mut bytes, start + 12, offset)?;
                        // The call it stands before.
                        left.next();
                    }
                    (kind, _) => return Err(format!("an object holds a relocation of the type {kind}")),
                }
            }
            match kind {
                Kind::Aside(at) => program.aside[at].bytes = bytes,
                kind => program.loaded[loaded_index(kind)].bytes = bytes,
            }
        }
    }
    let held = &mut program.loaded[data].bytes;
    held.resize((slots_at - program.loaded[data].address) as usize, 0);
    let mut addresses = vec![0; slots.len()];
    for (target, slot) in &slots {
        addresses[((slot - slots_at) / 8) as usize] = *target;
    }
    program.loaded[data].bytes.extend(addresses.into_iter().flat_map(u64::to_le_bytes));
    program.slots = slots;

    Ok(())
}

/// The table the unwinder finds the frame of an address in: the image's, and that of the program's own code.
fn frames(image: &Image, program: &Program<'_>, address: u64) -> Result<Vec<u8>, String> {
    let unknown = || "the frames of the code are written in an unknown way".to_owned();
    let segment = image.segments.iter().find(|segment| segment.p_type(LE) == elf::PT_GNU_EH_FRAME);
    let segment = segment.ok_or_else(unknown)?;
    let old = segment.p_vaddr(LE);
    let table = image.place(old).and_then(|at| image.bytes.get(at..at + segment.p_filesz(LE) as usize));
    let table = table.ok_or_else(unknown)?;
    let word =
        |bytes: &[u8], at: usize| -> Option<u32> { Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?)) };
    // The version, then how each address is written: from its own place, as a number, and from the table.
    if table.get(..4) != Some(&[1, 0x1b, 0x03, 0x3b]) {
        return Err(unknown());
    }
    let count = word(table, 8).ok_or_else(unknown)? as usize;
    let output = program.output(Kind::Frames);
    let mut own: Vec<(u64, u64)> = Vec::new();
    let bytes = output.bytes.as_slice();
    let mut at = 0;
    while at + 4 <= bytes.len() {
        let length = word(bytes, at).ok_or_else(unknown)? as usize;
        if length == 0 {
            at += 4;
            continue;
        }
        let back = word(bytes, at + 4).ok_or_else(unknown)? as usize;
        // A frame names the record it shares with others, which names none itself.
        if back != 0 {
            let common = (at + 4).checked_sub(back).ok_or_else(unknown)?;
            if bytes.get(common + 9..common + 12) != Some(b"zR\0") || bytes.get(common + 16) != Some(&0x1b) {
                return Err(unknown());
            }
            let from = word(bytes, at + 8).ok_or_else(unknown)?.cast_signed();
            let code = (output.address + at as u64 + 8).wrapping_add_signed(from.into());
            own.push((code, output.address + at as u64));
        }
        at += 4 + length;
    }
    own.sort_unstable();
    let mut written = Vec::with_capacity(12 + 8 * (count + own.len()));
    written.extend([1, 0x1b, 0x03, 0x3b]);
    let relative = |value: i64| i32::try_from(value).map_err(|_| "an address is out of reach".to_owned());
    written.extend(relative(output.address as i64 - (address as i64 + 4))?.to_le_bytes());
    written.extend(((count + own.len()) as u32).to_le_bytes());
    let moved = relative(old as i64 - address as i64)?;
    for entry in table.get(12..12 + 8 * count).ok_or_else(unknown)?.chunks_exact(4) {
        let value = i32::from_le_bytes(entry.try_into().map_err(|_| unknown())?);
        written.extend(value.checked_add(moved).ok_or_else(unknown)?.to_le_bytes());
    }
    for (code, frame) in own {
        written.extend(relative(code as i64 - address as i64)?.to_le_bytes());
        written.extend(relative(frame as i64 - address as i64)?.to_le_bytes());
    }

    Ok(written)
}

/// Links `objects` onto the image at `image` into `executable`.
///
/// # Errors
///
/// Returns what the objects or the image hold that this does not know, and the error of reading or writing a file.
pub(crate) fn link(objects: &[Object], ready: Ready, executable: &Path) -> Result<(), String> {
    let mut program = Program::read(objects)?;
    let Ready { image, exported, copy } = ready;

    // The program starts on a page of its own past what the image holds in the file and in memory, where its symbols and
    // then their names come right behind the image's. It holds its constants, its code and its data, each from a page of
    // its own on.
    let own_symbols = image.symbols.end as u64;
    let named: Vec<(&Part<'_>, &Symbol, Kind)> = program.named().collect();
    let own_names = own_symbols + (named.len() * size_of::<Symbol>()) as u64;
    let names_end = own_names + named.iter().map(|(part, symbol, _)| part.name(symbol).len() as u64 + 1).sum::<u64>();
    drop(named);
    let start = up(names_end.max(image.ends_in_memory - BASE), PAGE);
    let segments = image.segments.len() + 3;
    let table = start;
    let mut at = table + (segments * size_of::<Segment>()) as u64;
    for index in [0, 1] {
        at = up(at, program.loaded[index].align);
        program.loaded[index].address = BASE + at;
        at += program.loaded[index].bytes.len() as u64;
    }
    // A record of no length ends the frames.
    let frames_end = at;
    at = up(at + 4, 8);
    let frame_table = at;
    let own_frames = program.loaded[1].bytes.len() / 12 * 8;
    let held_frames = image
        .segments
        .iter()
        .find(|segment| segment.p_type(LE) == elf::PT_GNU_EH_FRAME)
        .map_or(0, |segment| segment.p_filesz(LE));
    let constants_end = at + 12 + held_frames + own_frames as u64;
    let code = up(constants_end, PAGE);
    program.loaded[2].address = BASE + code;
    let code_end = code + program.loaded[2].bytes.len() as u64;
    let data = up(code_end, PAGE);
    program.loaded[3].address = BASE + data;
    program.define()?;
    relocate(&mut program, &image, &exported)?;
    let data_end = data + program.loaded[3].bytes.len() as u64;
    let frame_bytes = frames(&image, &program, BASE + frame_table)?;
    if frame_table + frame_bytes.len() as u64 > constants_end {
        return Err("the frames of the code take more room than they have".to_owned());
    }
    let main = program.defined.get(b"main".as_slice()).ok_or("the program has no main")?;
    let (slot, _) = exported.symbols.get(SLOT.as_bytes()).ok_or("the image has no slot for the program")?;
    let slot = image.place(*slot).ok_or("the image has no slot for the program")?;

    // The table of segments, which the system reads the program by.
    let mut headers: Vec<Segment> = image.segments.clone();
    for header in &mut headers {
        match header.p_type(LE) {
            elf::PT_PHDR => place_segment(header, table, (segments * size_of::<Segment>()) as u64),
            elf::PT_GNU_EH_FRAME => place_segment(header, frame_table, frame_bytes.len() as u64),
            _ => {}
        }
    }
    let after = headers.iter().rposition(|header| header.p_type(LE) == elf::PT_LOAD).map_or(0, |last| last + 1);
    let added = [
        (elf::PF_R, start, constants_end),
        (elf::PF_R | elf::PF_X, code, code_end),
        (elf::PF_R | elf::PF_W, data, data_end),
    ]
    .map(|(flags, from, to)| {
        let mut header = headers[0];
        header.p_type.set(LE, elf::PT_LOAD);
        header.p_flags.set(LE, flags);
        header.p_align.set(LE, PAGE);
        place_segment(&mut header, from, to - from);

        header
    });
    headers.splice(after..after, added);

    // The symbols and the lines of the code, for a debugger and a profiler, and the sections that name them all.
    let mut sections = image.sections.clone();
    let mut section_names = image.section_names().to_vec();
    let mut tail: Vec<(u64, Vec<u8>)> = Vec::new();
    let first_own = sections.len();
    for (index, flags) in [(0, 0), (1, 0), (2, elf::SHF_EXECINSTR), (3, elf::SHF_WRITE)] {
        let output = &program.loaded[index];
        let name = titled(&mut section_names, &output.name);
        sections.push(section(
            (name, elf::SHT_PROGBITS, elf::SHF_ALLOC | flags),
            (output.address, output.address - BASE, output.bytes.len() as u64),
            (0, 0, output.align, 0),
        ));
    }
    let mut end = data_end;
    for output in &mut program.aside {
        let name = titled(&mut section_names, &output.name);
        let bytes = std::mem::take(&mut output.bytes);
        sections.push(section((name, elf::SHT_PROGBITS, 0), (0, end, bytes.len() as u64), (0, 0, 1, 0)));
        tail.push((end, bytes));
        end = tail.last().map_or(end, |(at, bytes)| at + bytes.len() as u64);
    }
    let names_at = image.names.start as u64;
    let (symbols, symbol_names) = symbols(&program, first_own, (own_names - names_at) as u32);
    let count = (image.symbols.len() + symbols.len()) / size_of::<Symbol>();
    let link = sections.len() as u32 + 1;
    let of_symbols = (image.symbols.start as u64, own_names - image.symbols.start as u64, count as u32);
    sections.extend(name_sections(&mut section_names, link, of_symbols, (names_at, names_end - names_at)));
    tail.extend([(own_symbols, symbols), (own_names, symbol_names)]);
    let title = titled(&mut section_names, b".shstrtab");
    let size = section_names.len() as u64;
    sections.push(section((title, elf::SHT_STRTAB, 0), (0, end, size), (0, 0, 1, 0)));
    tail.push((end, section_names));
    end += size;
    end = up(end, 8);
    let mut header = image.header;
    header.e_phoff.set(LE, table);
    header.e_phnum.set(LE, headers.len() as u16);
    header.e_shoff.set(LE, end);
    header.e_shnum.set(LE, sections.len() as u16);
    header.e_shstrndx.set(LE, sections.len() as u16 - 1);

    let written = (|| -> std::io::Result<()> {
        let copy = copy?;
        let file = &copy.file;
        file.write_all_at(bytes_of(&header), 0)?;
        file.write_all_at(&main.to_le_bytes(), slot as u64)?;
        let headers: Vec<u8> = headers.iter().flat_map(|header| bytes_of(header).to_vec()).collect();
        file.write_all_at(&headers, table)?;
        for output in &program.loaded {
            file.write_all_at(&output.bytes, output.address - BASE)?;
        }
        file.write_all_at(&[0; 4], frames_end)?;
        file.write_all_at(&frame_bytes, frame_table)?;
        for (at, bytes) in &tail {
            file.write_all_at(bytes, *at)?;
        }
        let sections: Vec<u8> = sections.iter().flat_map(|section| bytes_of(section).to_vec()).collect();
        file.write_all_at(&sections, end)?;

        copy.named(executable)
    })();

    written.map_err(|error| error.to_string())
}

fn place_segment(header: &mut Segment, at: u64, length: u64) {
    header.p_offset.set(LE, at);
    header.p_vaddr.set(LE, BASE + at);
    header.p_paddr.set(LE, BASE + at);
    header.p_filesz.set(LE, length);
    header.p_memsz.set(LE, length);
}

fn section(
    (name, kind, flags): (u32, u32, u32),
    (address, offset, size): (u64, u64, u64),
    (link, info, align, entry): (u32, u32, u64, u64),
) -> Section {
    use object::U32;
    use object::U64;

    Section {
        sh_name: U32::new(LE, name),
        sh_type: U32::new(LE, kind),
        sh_flags: U64::new(LE, flags.into()),
        sh_addr: U64::new(LE, address),
        sh_offset: U64::new(LE, offset),
        sh_size: U64::new(LE, size),
        sh_link: U32::new(LE, link),
        sh_info: U32::new(LE, info),
        sh_addralign: U64::new(LE, align),
        sh_entsize: U64::new(LE, entry),
    }
}

/// The symbols of the program, for a debugger and a profiler, and their names, which start `names` into all of them.
fn symbols(program: &Program<'_>, first: usize, names: u32) -> (Vec<u8>, Vec<u8>) {
    let (mut written, mut own_names) = (Vec::new(), Vec::new());
    for (part, symbol, kind) in program.named() {
        let mut held = *symbol;
        held.st_name.set(LE, names + own_names.len() as u32);
        held.st_info = symbol.st_type();
        held.st_shndx.set(LE, (first + loaded_index(kind)) as u16);
        held.st_value.set(LE, program.own(part, symbol).unwrap_or_default());
        own_names.extend(part.name(symbol));
        own_names.push(0);
        written.extend(bytes_of(&held));
    }

    (written, own_names)
}
