//! The table sharp/runtime reads the calls a program is in from: which function and line each part of the code is of.
//! It is read from the object's own debug information, so a call costs nothing until a program asks.

#![allow(clippy::little_endian_bytes, reason = "the table and what is kept of it are little-endian on each platform")]

use std::borrow::Cow;
use std::cell::RefCell;
use std::iter::repeat_with;

use addr2line::gimli;
use addr2line::gimli::Endianity;
use inkwell::AddressSpace;
use inkwell::attributes::AttributeLoc;
use inkwell::context::Context;
use inkwell::debug_info::AsDIScope;
use inkwell::debug_info::DICompileUnit;
use inkwell::debug_info::DIFlags;
use inkwell::debug_info::DIFlagsConstants;
use inkwell::debug_info::DWARFEmissionKind;
use inkwell::debug_info::DWARFSourceLanguage;
use inkwell::debug_info::DebugInfoBuilder;
use inkwell::module::FlagBehavior;
use inkwell::module::Module;
use inkwell::values::FunctionValue;
use inkwell::values::GlobalValue;
use mago_hash::HashMap;
use mago_hash::HashSet;
use object::Object;
use object::ObjectSection;
use object::ObjectSymbol;

use crate::mir;

/// The global `main` hands to the runtime, which holds the table once the code is written.
const TABLE: &str = "sharp.trace";

/// What a module has of the global the table is read from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Table {
    /// Its first value, which the object of the table takes the place of.
    Given,
    /// Only what loads it.
    Loaded,
    Unused,
}

/// What the table says of each function a trace lists.
pub(super) struct Traces<'context> {
    builder: DebugInfoBuilder<'context>,
    unit: DICompileUnit<'context>,
    listed: RefCell<HashMap<String, Listed>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Listed {
    name: Vec<u8>,
    file: String,
    instance: bool,
}

impl<'context> Traces<'context> {
    pub(super) fn new(module: &Module<'context>, table: Table) -> Self {
        let version = module.get_context().i32_type().const_int(3, false);
        module.add_basic_value_flag("Debug Info Version", FlagBehavior::Warning, version);
        let (builder, unit) = module.create_debug_info_builder(
            true,
            DWARFSourceLanguage::C,
            "program",
            "",
            "mago",
            true,
            "",
            0,
            "",
            DWARFEmissionKind::LineTablesOnly,
            0,
            true,
            // Without this a function nothing is inlined into says no name.
            true,
            "",
            "",
        );
        let pointer = module.get_context().ptr_type(AddressSpace::default());
        match table {
            Table::Given => module.add_global(pointer, None, TABLE).set_initializer(&pointer.const_null()),
            Table::Loaded => {
                module.add_global(pointer, None, TABLE);
            }
            Table::Unused => {}
        }

        Self { builder, unit, listed: RefCell::default() }
    }

    /// Gives `declared` the information its code is found by. One whose body says no line is listed in no trace.
    pub(super) fn declare(&self, context: &'context Context, declared: FunctionValue<'context>, body: &mir::Function) {
        let name = declared.get_name().to_string_lossy().into_owned();
        let site = body.body.iter().find_map(|statement| match statement {
            mir::Statement::Line(site) => Some(site),
            _ => None,
        });
        let line = site.map_or(0, |site| site.line);
        let file = self.unit.get_file();
        let kind = self.builder.create_subroutine_type(file, None, &[], DIFlags::PUBLIC);
        let scope = self.unit.as_debug_info_scope();
        let subprogram =
            self.builder.create_function(scope, &name, None, file, line, kind, true, true, line, DIFlags::PUBLIC, true);
        declared.set_subprogram(subprogram);
        // A call that returns to its caller's caller would leave the caller out.
        let kept = context.create_string_attribute("disable-tail-calls", "true");
        declared.add_attribute(AttributeLoc::Function, kept);
        let tables = inkwell::attributes::Attribute::get_named_enum_kind_id("uwtable");
        declared.add_attribute(AttributeLoc::Function, context.create_enum_attribute(tables, 2));
        if let Some(site) = site {
            let instance = body.body.iter().any(|statement| matches!(statement, mir::Statement::Instance));
            self.listed
                .borrow_mut()
                .insert(name, Listed { name: shown(body).to_vec(), file: site.file.clone(), instance });
        }
    }

    pub(super) fn builder(&self) -> &DebugInfoBuilder<'context> {
        &self.builder
    }

    pub(super) fn finish(&self) {
        self.builder.finalize();
    }

    /// What the table says of each function, once the builder is done with its debug information.
    pub(super) fn into_listed(self) -> HashMap<String, Listed> {
        self.listed.into_inner()
    }
}

/// A function of an object as its debug information says: its name, its length, and the lines of its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sampled {
    pub(super) name: String,
    length: u64,
    rows: Rows,
}

/// What the debug information of `object` says of each function it holds.
pub(super) fn read(object: &[u8]) -> Result<Vec<Sampled>, String> {
    let parsed = object::File::parse(object).map_err(|error| error.to_string())?;
    let endian = if parsed.is_little_endian() { gimli::RunTimeEndian::Little } else { gimli::RunTimeEndian::Big };
    let sections = gimli::DwarfSections::load(|id: gimli::SectionId| -> Result<Vec<u8>, String> {
        // Mach-O writes `.debug_line` as `__debug_line`, which `section_by_name` finds under the first name.
        parsed.section_by_name(id.name()).map_or_else(|| Ok(Vec::new()), |section| relocated(&parsed, &section))
    })?;
    let code = Code::read(&parsed, &sections, endian)?;

    code.functions
        .iter()
        .map(|(name, start, length)| {
            Ok(Sampled { name: name.clone(), length: *length, rows: code.rows(*start, *length)? })
        })
        .collect()
}

/// Appends the bytes [`said`] reads back.
pub(super) fn say(functions: &[Sampled], listed: &HashMap<String, Listed>, bytes: &mut Vec<u8>) {
    let number = |bytes: &mut Vec<u8>, value: u64| bytes.extend(value.to_le_bytes());
    let text = |bytes: &mut Vec<u8>, value: &[u8]| {
        bytes.extend((value.len() as u64).to_le_bytes());
        bytes.extend(value);
    };
    number(bytes, listed.len() as u64);
    for (symbol, held) in listed {
        text(bytes, symbol.as_bytes());
        text(bytes, &held.name);
        text(bytes, held.file.as_bytes());
        number(bytes, held.instance.into());
    }
    number(bytes, functions.len() as u64);
    for function in functions {
        text(bytes, function.name.as_bytes());
        number(bytes, function.length);
        number(bytes, function.rows.len() as u64);
        for (offset, levels) in &function.rows {
            number(bytes, *offset);
            number(bytes, levels.len() as u64);
            for (name, line) in levels {
                text(bytes, name.as_bytes());
                number(bytes, (*line).into());
            }
        }
    }
}

/// A function that is listed, by its symbol.
type NamedListed = (String, Listed);

/// What [`say`] wrote: each function, and what the table says of it. None for bytes it did not write.
pub(super) fn said(bytes: &[u8]) -> Option<(Vec<Sampled>, Vec<NamedListed>)> {
    let rest = std::cell::Cell::new(bytes);
    let number = || {
        let (value, after) = rest.get().split_first_chunk::<8>()?;
        rest.set(after);

        Some(u64::from_le_bytes(*value))
    };
    let bytes = || {
        let length = usize::try_from(number()?).ok()?;
        let (value, after) = rest.get().split_at_checked(length)?;
        rest.set(after);

        Some(value.to_vec())
    };
    let text = || String::from_utf8(bytes()?).ok();
    let count = || usize::try_from(number()?).ok();
    let site = || Some((text()?, u32::try_from(number()?).ok()?));
    let row = || Some((number()?, repeat_with(site).take(count()?).collect::<Option<_>>()?));
    let sampled = || {
        let (name, length) = (text()?, number()?);

        Some(Sampled { name, length, rows: repeat_with(row).take(count()?).collect::<Option<_>>()? })
    };
    let named = || Some((text()?, Listed { name: bytes()?, file: text()?, instance: number()? != 0 }));
    let listed = repeat_with(named).take(count()?).collect::<Option<_>>()?;
    let functions = repeat_with(sampled).take(count()?).collect::<Option<_>>()?;

    Some((functions, listed))
}

/// The bytes of a table as they are written, and the address each place in them holds: that of another byte of them, or
/// of a function.
#[derive(Default)]
struct Written<'said> {
    bytes: Vec<u8>,
    own: Vec<(usize, usize)>,
    functions: Vec<(usize, &'said str)>,
    texts: HashMap<&'said [u8], usize>,
}

impl<'said> Written<'said> {
    fn number(&mut self, value: u64) {
        self.bytes.extend(value.to_le_bytes());
    }

    /// The address of the byte at `place`, or none.
    fn address(&mut self, place: Option<usize>) {
        if let Some(place) = place {
            self.own.push((self.bytes.len(), place));
        }
        self.number(0);
    }

    fn text(&mut self, text: &'said [u8]) -> usize {
        *self.texts.entry(text).or_insert_with(|| {
            let place = self.bytes.len();
            self.bytes.extend(text);

            place
        })
    }
}

/// The object of the table of the functions `samples` hold, which defines the global `main` loads it from. Every field
/// of `sharp/runtime/src/trace.rs`'s table is eight bytes long.
pub(super) fn object(listed: &HashMap<String, Listed>, samples: &[Sampled]) -> Result<Vec<u8>, String> {
    struct Site<'said> {
        shown: &'said Listed,
        line: u32,
        outer: u64,
    }
    let mut sites: Vec<Site<'_>> = Vec::new();
    let mut kept: HashMap<(&str, u32, u64), u64> = HashMap::default();
    let mut functions: Vec<(&Sampled, Vec<(u64, u64)>)> = Vec::new();
    for sample in samples {
        let mut rows = Vec::new();
        let mut last = None;
        for (offset, levels) in &sample.rows {
            // The outermost first, as each inner site names the one around it.
            let mut outer = 0;
            for (function, line) in levels.iter().rev() {
                let Some(shown) = listed.get(function) else {
                    continue;
                };
                outer = *kept.entry((function, *line, outer)).or_insert_with(|| {
                    sites.push(Site { shown, line: *line, outer });

                    sites.len() as u64
                });
            }
            if last != Some(outer) {
                last = Some(outer);
                rows.push((*offset, outer));
            }
        }
        if !rows.is_empty() {
            functions.push((sample, rows));
        }
    }

    // The global comes first, as an address in the object is counted from a symbol, and it is the object's one.
    let mut written = Written::default();
    written.number(0);
    let texts: Vec<(usize, usize)> =
        sites.iter().map(|site| (written.text(&site.shown.name), written.text(site.shown.file.as_bytes()))).collect();
    written.bytes.resize(written.bytes.len().next_multiple_of(8), 0);
    let sites_at = written.bytes.len();
    for (site, (name, file)) in sites.iter().zip(texts) {
        written.address(Some(name));
        written.number(site.shown.name.len() as u64);
        written.address(Some(file));
        written.number(site.shown.file.len() as u64);
        written.number(site.line.into());
        written.number(site.shown.instance.into());
        written.number(site.outer);
    }
    let mut rows_at = Vec::with_capacity(functions.len());
    for (_, rows) in &functions {
        rows_at.push(written.bytes.len());
        for (offset, site) in rows {
            written.number(*offset);
            written.number(*site);
        }
    }
    let functions_at = written.bytes.len();
    for ((sample, rows), at) in functions.iter().zip(rows_at) {
        written.functions.push((written.bytes.len(), &sample.name));
        written.number(0);
        written.number(sample.length);
        written.address(Some(at));
        written.number(rows.len() as u64);
    }
    if !functions.is_empty() {
        written.own.push((0, written.bytes.len()));
        written.address(Some(functions_at));
        written.number(functions.len() as u64);
        written.address((!sites.is_empty()).then_some(sites_at));
        written.number(sites.len() as u64);
    }

    in_an_object(&written).map_err(|error| error.to_string())
}

/// The object whose one section holds what is `written`.
fn in_an_object(written: &Written<'_>) -> object::write::Result<Vec<u8>> {
    use object::SymbolFlags;
    use object::SymbolKind;
    use object::SymbolScope;
    use object::write::StandardSection;
    use object::write::Symbol;
    use object::write::SymbolSection;

    let format = if cfg!(target_os = "macos") { object::BinaryFormat::MachO } else { object::BinaryFormat::Elf };
    let architecture =
        if cfg!(target_arch = "aarch64") { object::Architecture::Aarch64 } else { object::Architecture::X86_64 };
    let mut held = object::write::Object::new(format, architecture, object::Endianness::Little);
    let section = held.section_id(StandardSection::ReadOnlyDataWithRel);
    let symbol = |name: &str, kind: SymbolKind, section: SymbolSection| Symbol {
        name: name.as_bytes().to_vec(),
        value: 0,
        size: 0,
        kind,
        scope: if section == SymbolSection::Undefined { SymbolScope::Unknown } else { SymbolScope::Linkage },
        weak: false,
        section,
        flags: SymbolFlags::None,
    };
    let table = held.add_symbol(symbol(TABLE, SymbolKind::Data, SymbolSection::Undefined));
    held.add_symbol_data(table, section, &written.bytes, 16);
    let own = written.own.iter().map(|(at, place)| (*at, table, *place));
    let mut points: Vec<(usize, object::write::SymbolId, usize)> = own.collect();
    for (at, name) in &written.functions {
        points.push((*at, held.add_symbol(symbol(name, SymbolKind::Text, SymbolSection::Undefined)), 0));
    }
    for (at, symbol, addend) in points {
        held.add_relocation(
            section,
            object::write::Relocation {
                offset: at as u64,
                symbol,
                addend: addend as i64,
                flags: object::RelocationFlags::Generic {
                    kind: object::RelocationKind::Absolute,
                    encoding: object::RelocationEncoding::Generic,
                    size: 64,
                },
            },
        )?;
    }

    held.write()
}

/// Where code starts, and the functions and lines it is of.
type Rows = Vec<(u64, Vec<(String, u32)>)>;

/// The functions of an object's code, and what its debug information says of each address.
struct Code<'data> {
    /// Each function's name, address and length.
    functions: Vec<(String, u64, u64)>,
    context: addr2line::Context<gimli::EndianSlice<'data, gimli::RunTimeEndian>>,
}

impl<'data> Code<'data> {
    fn read(
        parsed: &object::File<'_>,
        sections: &'data gimli::DwarfSections<Vec<u8>>,
        endian: gimli::RunTimeEndian,
    ) -> Result<Self, String> {
        let dwarf = sections.borrow(|section| gimli::EndianSlice::new(section, endian));
        let context = addr2line::Context::from_dwarf(dwarf).map_err(|error| error.to_string())?;

        let mut starts: Vec<(u64, String, u64)> = Vec::new();
        for symbol in parsed.symbols() {
            let Some(index) = symbol.section_index() else {
                continue;
            };
            let section = parsed.section_by_index(index).map_err(|error| error.to_string())?;
            if section.kind() != object::SectionKind::Text {
                continue;
            }
            let Ok(name) = symbol.name() else {
                continue;
            };
            let name = match parsed.format() {
                object::BinaryFormat::MachO => name.strip_prefix('_').unwrap_or(name),
                _ => name,
            };
            if !name.is_empty() {
                starts.push((symbol.address(), name.to_owned(), section.address() + section.size()));
            }
        }
        starts.sort();
        let functions = starts
            .iter()
            .enumerate()
            .map(|(at, (start, name, end))| {
                let next = starts[at + 1..].iter().map(|next| next.0).find(|next| next > start);
                (name.clone(), *start, next.unwrap_or(*end).min(*end).saturating_sub(*start))
            })
            .collect();

        Ok(Self { functions, context })
    }

    /// Where each line of the function starts, from its own start, with the functions that code is of, the one
    /// inlined deepest first.
    fn rows(&self, start: u64, length: u64) -> Result<Rows, String> {
        let failed = |error: gimli::Error| error.to_string();
        let mut addresses = HashSet::default();
        for (address, _, _) in self.context.find_location_range(start, start + length).map_err(failed)? {
            addresses.insert(address.max(start));
        }
        let mut addresses: Vec<_> = addresses.into_iter().collect();
        addresses.sort_unstable();

        addresses
            .into_iter()
            .map(|address| {
                let mut frames = self.context.find_frames(address).skip_all_loads().map_err(failed)?;
                let mut levels = Vec::new();
                while let Some(frame) = frames.next().map_err(failed)? {
                    let name = frame.function.as_ref().and_then(|name| name.raw_name().ok()).map(Cow::into_owned);
                    let line = frame.location.and_then(|location| location.line).unwrap_or(0);
                    if let Some(name) = name {
                        levels.push((name, line));
                    }
                }

                Ok((address - start, levels))
            })
            .collect()
    }
}

/// A section's bytes, with the addresses a link would fill in: each as its place in its own section.
fn relocated(parsed: &object::File<'_>, section: &object::Section<'_, '_>) -> Result<Vec<u8>, String> {
    let mut bytes = section.uncompressed_data().map_err(|error| error.to_string())?.into_owned();
    for (offset, relocation) in section.relocations() {
        let width = usize::from(relocation.size() / 8);
        let Some(held) = usize::try_from(offset).ok().and_then(|at| bytes.get_mut(at..at + width)) else {
            continue;
        };
        if width == 0 || width > 8 || relocation.kind() != object::RelocationKind::Absolute {
            continue;
        }
        let target = match relocation.target() {
            object::RelocationTarget::Symbol(index) => {
                parsed.symbol_by_index(index).map_err(|error| error.to_string())?.address()
            }
            // The bytes already hold an address in the section.
            _ => 0,
        };
        let mut word = [0; 8];
        word[..width].copy_from_slice(held);
        let addend = if relocation.has_implicit_addend() { gimli::LittleEndian.read_u64(&word) } else { 0 };
        let value = target.wrapping_add(addend).wrapping_add(relocation.addend().cast_unsigned());
        gimli::LittleEndian.write_u64(&mut word, value);
        held.copy_from_slice(&word[..width]);
    }

    Ok(bytes)
}

/// The name a trace lists the function by.
pub(super) fn shown(function: &mir::Function) -> &[u8] {
    let shown = function.body.iter().find_map(|statement| match statement {
        mir::Statement::Shown(name) => Some(name),
        _ => None,
    });

    shown.unwrap_or(&function.name)
}

/// The global `main` loads the table from.
pub(super) fn table<'context>(module: &Module<'context>) -> Option<GlobalValue<'context>> {
    module.get_global(TABLE)
}
