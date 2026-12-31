//! The table sharp/runtime reads the calls a program is in from: which function and line each part of the code is of.
//! It is read from the object's own debug information, so a call costs nothing until a program asks.

use std::borrow::Cow;
use std::cell::RefCell;

use addr2line::gimli;
use addr2line::gimli::Endianity;
use inkwell::AddressSpace;
use inkwell::attributes::AttributeLoc;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::debug_info::AsDIScope;
use inkwell::debug_info::DICompileUnit;
use inkwell::debug_info::DIFlags;
use inkwell::debug_info::DIFlagsConstants;
use inkwell::debug_info::DWARFEmissionKind;
use inkwell::debug_info::DWARFSourceLanguage;
use inkwell::debug_info::DebugInfoBuilder;
use inkwell::module::FlagBehavior;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::FunctionValue;
use inkwell::values::GlobalValue;
use inkwell::values::PointerValue;
use inkwell::values::StructValue;
use mago_hash::HashMap;
use mago_hash::HashSet;
use object::Object;
use object::ObjectSection;
use object::ObjectSymbol;

use crate::mir;

/// The global `main` hands to the runtime, which holds the table once the code is written.
const TABLE: &str = "sharp.trace";

/// What the table says of each function a trace lists.
pub(super) struct Traces<'context> {
    builder: DebugInfoBuilder<'context>,
    unit: DICompileUnit<'context>,
    listed: RefCell<HashMap<String, Listed>>,
    /// Whether a trace lists some function. Nothing walks the stack of a program without one.
    pub(super) lists: bool,
}

#[derive(Debug)]
struct Listed {
    name: Vec<u8>,
    file: String,
    instance: bool,
}

impl<'context> Traces<'context> {
    pub(super) fn new(module: &Module<'context>, program: &mir::Program) -> Self {
        let lists = program.functions.iter().any(|function| first_site(function).is_some());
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
        if lists {
            let pointer = module.get_context().ptr_type(AddressSpace::default());
            module.add_global(pointer, None, TABLE).set_initializer(&pointer.const_null());
        }

        Self { builder, unit, listed: RefCell::default(), lists }
    }

    /// Gives `declared` the information its code is found by. One whose body says no line is listed in no trace.
    pub(super) fn declare(&self, context: &'context Context, declared: FunctionValue<'context>, body: &mir::Function) {
        let name = declared.get_name().to_string_lossy().into_owned();
        let site = first_site(body);
        let line = site.map_or(0, |site| site.line);
        let file = self.unit.get_file();
        let kind = self.builder.create_subroutine_type(file, None, &[], DIFlags::PUBLIC);
        let scope = self.unit.as_debug_info_scope();
        let subprogram =
            self.builder.create_function(scope, &name, None, file, line, kind, true, true, line, DIFlags::PUBLIC, true);
        declared.set_subprogram(subprogram);
        if !self.lists {
            // Nothing goes back over its frame, so no table says how to.
            let never = inkwell::attributes::Attribute::get_named_enum_kind_id("nounwind");
            declared.add_attribute(AttributeLoc::Function, context.create_enum_attribute(never, 0));
            return;
        }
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

    /// Has the code that follows in `function`, which no source writes, say that it is of no line. The program's own
    /// functions keep their lines where LLVM puts them in place of a call only inside code that says one.
    pub(super) fn unlisted(
        &self,
        context: &'context Context,
        writer: &Builder<'context>,
        function: FunctionValue<'context>,
    ) {
        let file = self.unit.get_file();
        let kind = self.builder.create_subroutine_type(file, None, &[], DIFlags::PUBLIC);
        let scope = self.unit.as_debug_info_scope();
        let name = function.get_name().to_string_lossy();
        let subprogram =
            self.builder.create_function(scope, &name, None, file, 0, kind, true, true, 0, DIFlags::PUBLIC, true);
        function.set_subprogram(subprogram);
        let scope = subprogram.as_debug_info_scope();
        writer.set_current_debug_location(self.builder.create_debug_location(context, 0, 0, scope, None));
    }

    pub(super) fn builder(&self) -> &DebugInfoBuilder<'context> {
        &self.builder
    }

    pub(super) fn finish(&self) {
        self.builder.finalize();
    }

    /// Writes the table of the code in `object`, the module's own, into `module`.
    pub(super) fn write(
        &self,
        context: &'context Context,
        module: &Module<'context>,
        object: &[u8],
    ) -> Result<(), String> {
        let parsed = object::File::parse(object).map_err(|error| error.to_string())?;
        let endian = if parsed.is_little_endian() { gimli::RunTimeEndian::Little } else { gimli::RunTimeEndian::Big };
        let sections = gimli::DwarfSections::load(|id: gimli::SectionId| -> Result<Vec<u8>, String> {
            // Mach-O writes `.debug_line` as `__debug_line`, which `section_by_name` finds under the first name.
            parsed.section_by_name(id.name()).map_or_else(|| Ok(Vec::new()), |section| relocated(&parsed, &section))
        })?;
        let code = Code::read(&parsed, &sections, endian)?;
        let integer = context.i64_type();
        let pointer = context.ptr_type(AddressSpace::default());
        let number = |value: u64| integer.const_int(value, false);
        let mut texts: HashMap<Vec<u8>, PointerValue<'context>> = HashMap::default();
        let mut text = |bytes: &[u8]| {
            *texts.entry(bytes.to_vec()).or_insert_with(|| {
                let held = context.const_string(bytes, false);
                private(module, held.get_type().into(), &held).as_pointer_value()
            })
        };
        let mut sites: Vec<StructValue<'context>> = Vec::new();
        let mut kept: HashMap<(String, u32, u64), u64> = HashMap::default();
        let mut functions: Vec<StructValue<'context>> = Vec::new();
        for (name, start, length) in &code.functions {
            let Some(declared) = module.get_function(name) else {
                continue;
            };
            let mut rows: Vec<StructValue<'context>> = Vec::new();
            let mut last = None;
            for (offset, levels) in code.rows(*start, *length)? {
                // The outermost first, as each inner site names the one around it.
                let mut outer = 0;
                for (function, line) in levels.into_iter().rev() {
                    let held = self.listed.borrow();
                    let Some(listed) = held.get(&function) else {
                        continue;
                    };
                    outer = *kept.entry((function.clone(), line, outer)).or_insert_with(|| {
                        let (name, file) = (listed.name.as_slice(), listed.file.as_bytes());
                        let held = [
                            text(name).into(),
                            number(name.len() as u64).into(),
                            text(file).into(),
                            number(file.len() as u64).into(),
                            number(line.into()).into(),
                            number(listed.instance.into()).into(),
                            number(outer).into(),
                        ];
                        sites.push(context.const_struct(&held, false));
                        sites.len() as u64
                    });
                }
                if last != Some(outer) {
                    last = Some(outer);
                    let held = [number(offset).into(), number(outer).into()];
                    rows.push(context.const_struct(&held, false));
                }
            }
            if rows.is_empty() {
                continue;
            }
            let (rows, count) = array(context, module, &rows);
            let start = declared.as_global_value().as_pointer_value();
            let held = [start.into(), number(*length).into(), rows.into(), number(count).into()];
            functions.push(context.const_struct(&held, false));
        }
        if functions.is_empty() {
            return Ok(());
        }
        let (functions, count) = array(context, module, &functions);
        let (sites, sites_count) =
            if sites.is_empty() { (pointer.const_null(), 0) } else { array(context, module, &sites) };
        let held = [functions.into(), number(count).into(), sites.into(), number(sites_count).into()];
        let table = context.const_struct(&held, false);
        let table = private(module, table.get_type().into(), &table);
        let global = module.get_global(TABLE).ok_or("the module holds no place for its table")?;
        global.set_initializer(&table.as_pointer_value());

        Ok(())
    }
}

/// Where the body starts, as it says itself.
fn first_site(body: &mir::Function) -> Option<&mir::Site> {
    body.body.iter().find_map(|statement| match statement {
        mir::Statement::Line(site) => Some(site),
        _ => None,
    })
}

pub(super) fn private<'context>(
    module: &Module<'context>,
    kind: inkwell::types::BasicTypeEnum<'context>,
    value: &dyn inkwell::values::BasicValue<'context>,
) -> GlobalValue<'context> {
    let global = module.add_global(kind, None, "trace");
    global.set_initializer(value);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);

    global
}

fn array<'context>(
    context: &'context Context,
    module: &Module<'context>,
    values: &[StructValue<'context>],
) -> (PointerValue<'context>, u64) {
    let Some(first) = values.first() else {
        return (context.ptr_type(AddressSpace::default()).const_null(), 0);
    };
    let held = first.get_type().const_array(values);

    (private(module, held.get_type().into(), &held).as_pointer_value(), values.len() as u64)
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
