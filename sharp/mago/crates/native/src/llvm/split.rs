//! Splits the WebAssembly of an app's pages into files a page loads alone, as a bundler splits an app's JavaScript into
//! chunks: one module that every page runs, and one for each set of pages that some of the code serves and no other
//! does.
//!
//! LLVM's module says what each page reaches. lld then links all of it once, so each address and each place in the
//! table of functions is known, and the functions and the data of a set are moved as they are. A module takes the memory,
//! the table, and the functions it calls from the modules loaded before it: a set's functions call only functions of
//! every page's, or of a set that holds all of its pages.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use inkwell::llvm_sys::core::LLVMGetFirstBasicBlock;
use inkwell::llvm_sys::core::LLVMGetFirstInstruction;
use inkwell::llvm_sys::core::LLVMGetInitializer;
use inkwell::llvm_sys::core::LLVMGetNextBasicBlock;
use inkwell::llvm_sys::core::LLVMGetNextInstruction;
use inkwell::llvm_sys::core::LLVMGetNumOperands;
use inkwell::llvm_sys::core::LLVMGetOperand;
use inkwell::llvm_sys::core::LLVMIsAFunction;
use inkwell::llvm_sys::core::LLVMIsAGlobalVariable;
use inkwell::llvm_sys::core::LLVMIsConstant;
use inkwell::llvm_sys::prelude::LLVMValueRef;
use inkwell::module::Module;
use inkwell::values::AsValueRef;
use inkwell::values::FunctionValue;
use inkwell::values::UnnamedAddress;
use mago_hash::HashMap;
use mago_hash::HashSet;
use serde::Deserialize;
use serde::Serialize;
use wasm_encoder::CodeSection;
use wasm_encoder::ConstExpr;
use wasm_encoder::DataSection;
use wasm_encoder::ElementSection;
use wasm_encoder::Elements;
use wasm_encoder::EntityType;
use wasm_encoder::ExportKind;
use wasm_encoder::ExportSection;
use wasm_encoder::FunctionSection;
use wasm_encoder::GlobalSection;
use wasm_encoder::ImportSection;
use wasm_encoder::MemorySection;
use wasm_encoder::MemoryType;
use wasm_encoder::RefType;
use wasm_encoder::TableSection;
use wasm_encoder::TableType;
use wasm_encoder::TypeSection;
use wasm_encoder::reencode::Error;
use wasm_encoder::reencode::Reencode;
use wasmparser::DataKind;
use wasmparser::ElementItems;
use wasmparser::ElementKind;
use wasmparser::FuncType;
use wasmparser::FunctionBody;
use wasmparser::KnownCustom;
use wasmparser::Name;
use wasmparser::Operator;
use wasmparser::Parser;
use wasmparser::Payload;
use wasmparser::TypeRef;

/// The modules an app's pages are, each without the names of its functions.
#[derive(Serialize, Deserialize)]
pub struct Pages {
    /// What every page runs.
    pub program: Vec<u8>,
    /// What some pages run, in the order a page loads the ones that hold it.
    pub parts: Vec<Part>,
}

#[derive(Serialize, Deserialize)]
pub struct Part {
    /// The places of the pages that run it in the app's list.
    pub pages: Vec<usize>,
    pub module: Vec<u8>,
}

/// The names the modules share what each of them has by.
const SHARED: &str = "m";
const MEMORY: &str = "memory";
const TABLE: &str = "table";

/// The bytes of code a set of more than one page is worth a file for. Less than that is every page's.
const WORTH: usize = 1024;

/// What the name of the data of a set starts with.
const DATA: &str = ".pages.";

/// Which set of pages each function of the app's belongs to, and the pages of each set. Every other function is every
/// page's.
#[derive(Default)]
pub struct Sets {
    pages: Vec<Vec<usize>>,
    functions: HashMap<String, usize>,
    /// Each set whose code or data names some of another set's, with that other.
    names: BTreeSet<(usize, usize)>,
}

/// The constants a function's code or a global's first value names.
fn named_by(value: LLVMValueRef) -> Vec<LLVMValueRef> {
    let mut named = Vec::new();
    let mut operands = |user: LLVMValueRef| {
        // SAFETY: `user` is an instruction or a constant of a live module, and each place is below its count.
        unsafe {
            for place in 0..LLVMGetNumOperands(user) {
                let operand = LLVMGetOperand(user, place as u32);
                if !operand.is_null() && LLVMIsConstant(operand) != 0 {
                    named.push(operand);
                }
            }
        }
    };
    // SAFETY: as above, and a function's blocks and instructions are read while nothing changes them.
    unsafe {
        if !LLVMIsAFunction(value).is_null() {
            let mut block = LLVMGetFirstBasicBlock(value);
            while !block.is_null() {
                let mut instruction = LLVMGetFirstInstruction(block);
                while !instruction.is_null() {
                    operands(instruction);
                    instruction = LLVMGetNextInstruction(instruction);
                }
                block = LLVMGetNextBasicBlock(block);
            }
        } else if !LLVMIsAGlobalVariable(value).is_null() {
            let first = LLVMGetInitializer(value);
            if !first.is_null() {
                named.push(first);
            }
        } else {
            operands(value);
        }
    }

    named
}

/// Everything `roots` reach that `held` doesn't hold.
fn reached(roots: impl Iterator<Item = LLVMValueRef>, held: &HashSet<LLVMValueRef>) -> HashSet<LLVMValueRef> {
    let mut found = HashSet::default();
    let mut left: Vec<LLVMValueRef> = roots.collect();
    while let Some(value) = left.pop() {
        if !held.contains(&value) && found.insert(value) {
            left.extend(named_by(value));
        }
    }

    found
}

/// Finds which pages alone reach each function and each global of the optimized `module`, and names the data of each
/// set. JavaScript calls `exports` in every page, and each of `starts` in its own.
pub fn sets<'context>(
    module: &Module<'context>,
    exports: &[FunctionValue<'context>],
    starts: &[FunctionValue<'context>],
) -> Sets {
    if starts.len() < 2 {
        return Sets::default();
    }
    let shared = reached(exports.iter().map(AsValueRef::as_value_ref), &HashSet::default());
    let mut by: HashMap<LLVMValueRef, Vec<usize>> = HashMap::default();
    for (page, start) in starts.iter().enumerate() {
        for value in reached(std::iter::once(start.as_value_ref()), &shared) {
            by.entry(value).or_default().push(page);
        }
    }
    by.retain(|_, pages| pages.len() < starts.len());
    let mut sets = Sets::default();
    let mut numbers: BTreeMap<&Vec<usize>, usize> = BTreeMap::new();
    for pages in by.values() {
        numbers.entry(pages).or_default();
    }
    for (place, (pages, number)) in numbers.iter_mut().enumerate() {
        *number = place;
        sets.pages.push((*pages).clone());
    }
    for function in module.get_functions().filter(|function| function.count_basic_blocks() > 0) {
        if let Some(pages) = by.get(&function.as_value_ref()) {
            sets.functions.insert(function.get_name().to_string_lossy().into_owned(), numbers[pages]);
        }
    }
    for global in module.get_globals() {
        let (Some(pages), Some(first)) = (by.get(&global.as_value_ref()), global.get_initializer()) else { continue };
        // A global of zeros has no bytes in a file.
        let zeros = match first {
            inkwell::values::BasicValueEnum::ArrayValue(value) => value.is_null(),
            inkwell::values::BasicValueEnum::StructValue(value) => value.is_null(),
            inkwell::values::BasicValueEnum::IntValue(value) => value.is_null(),
            inkwell::values::BasicValueEnum::PointerValue(value) => value.is_null(),
            _ => false,
        };
        if zeros {
            continue;
        }
        // lld would join a text of one set with the same one of another.
        global.set_unnamed_address(UnnamedAddress::None);
        let kind = if global.is_constant() { "read" } else { "written" };
        global.set_section(Some(&format!("{DATA}{}.{kind}", numbers[pages])));
    }
    for (value, pages) in &by {
        for other in named_by(*value).iter().filter_map(|named| by.get(named)).filter(|other| *other != pages) {
            if let (Some(&one), Some(&other)) = (numbers.get(pages), numbers.get(other)) {
                sets.names.insert((one, other));
            }
        }
    }

    sets
}

/// The linked module's parts, each by its place in it.
#[derive(Default)]
struct Linked<'text> {
    types: Vec<FuncType>,
    /// The type and the name of each function JavaScript gives.
    given: Vec<(u32, &'text str, &'text str)>,
    /// The type of each function the module has, and its code.
    functions: Vec<u32>,
    bodies: Vec<FunctionBody<'text>>,
    table: u64,
    memory: u64,
    globals: Vec<wasmparser::Global<'text>>,
    exports: Vec<wasmparser::Export<'text>>,
    /// The function at each place of the table that has one.
    placed: BTreeMap<u32, u32>,
    data: Vec<(u32, &'text [u8])>,
    function_names: HashMap<u32, &'text str>,
    data_names: HashMap<u32, &'text str>,
}

fn told(error: impl std::fmt::Display) -> String {
    format!("The module of the pages can't be split: {error}.")
}

/// The number a segment starts at.
fn start(offset: &wasmparser::ConstExpr<'_>) -> Result<u32, String> {
    match offset.get_operators_reader().read().map_err(told)? {
        Operator::I32Const { value } => Ok(value as u32),
        _ => Err(told("a segment starts at no number")),
    }
}

impl<'text> Linked<'text> {
    fn read(module: &'text [u8]) -> Result<Self, String> {
        let mut read = Self::default();
        for payload in Parser::new(0).parse_all(module) {
            match payload.map_err(told)? {
                Payload::TypeSection(types) => {
                    for kind in types.into_iter_err_on_gc_types() {
                        read.types.push(kind.map_err(told)?);
                    }
                }
                Payload::ImportSection(imports) => {
                    for import in imports.into_imports() {
                        let import = import.map_err(told)?;
                        let TypeRef::Func(kind) = import.ty else {
                            return Err(told("it takes more than functions"));
                        };
                        read.given.push((kind, import.module, import.name));
                    }
                }
                Payload::FunctionSection(functions) => {
                    read.functions = functions.into_iter().collect::<Result<_, _>>().map_err(told)?;
                }
                Payload::TableSection(tables) => {
                    for table in tables {
                        read.table = table.map_err(told)?.ty.initial;
                    }
                }
                Payload::MemorySection(memories) => {
                    for memory in memories {
                        read.memory = memory.map_err(told)?.initial;
                    }
                }
                Payload::GlobalSection(globals) => {
                    read.globals = globals.into_iter().collect::<Result<_, _>>().map_err(told)?;
                }
                Payload::ExportSection(exports) => {
                    read.exports = exports.into_iter().collect::<Result<_, _>>().map_err(told)?;
                }
                Payload::ElementSection(elements) => {
                    for element in elements {
                        let element = element.map_err(told)?;
                        let (ElementKind::Active { offset_expr, .. }, ElementItems::Functions(functions)) =
                            (element.kind, element.items)
                        else {
                            return Err(told("its table holds more than functions"));
                        };
                        let first = start(&offset_expr)?;
                        for (place, function) in functions.into_iter().enumerate() {
                            read.placed.insert(first + place as u32, function.map_err(told)?);
                        }
                    }
                }
                Payload::CodeSectionEntry(body) => read.bodies.push(body),
                Payload::DataSection(data) => {
                    for data in data {
                        let data = data.map_err(told)?;
                        let DataKind::Active { offset_expr, .. } = data.kind else {
                            return Err(told("some of its data has no place"));
                        };
                        read.data.push((start(&offset_expr)?, data.data));
                    }
                }
                Payload::CustomSection(custom) => {
                    let KnownCustom::Name(names) = custom.as_known() else { continue };
                    for name in names {
                        let (held, names) = match name.map_err(told)? {
                            Name::Function(names) => (&mut read.function_names, names),
                            Name::Data(names) => (&mut read.data_names, names),
                            _ => continue,
                        };
                        for name in names {
                            let name = name.map_err(told)?;
                            held.insert(name.index, name.name);
                        }
                    }
                }
                _ => {}
            }
        }

        Ok(read)
    }

    /// The functions the code of the function calls or takes, each once.
    fn calls(&self, function: usize) -> Result<BTreeSet<u32>, String> {
        let mut called = BTreeSet::new();
        for operator in self.bodies[function].get_operators_reader().map_err(told)? {
            match operator.map_err(told)? {
                Operator::Call { function_index }
                | Operator::ReturnCall { function_index }
                | Operator::RefFunc { function_index } => {
                    called.insert(function_index);
                }
                _ => {}
            }
        }

        Ok(called)
    }
}

/// Writes one module's code with its own numbers in the place of the linked module's.
struct Numbers<'linked, 'text> {
    linked: &'linked Linked<'text>,
    types: BTreeMap<u32, u32>,
    written: TypeSection,
    functions: HashMap<u32, u32>,
    /// The globals a part takes from the program, or none in the program, which has each.
    globals: Option<Vec<u32>>,
}

impl Reencode for Numbers<'_, '_> {
    type Error = std::convert::Infallible;

    fn type_index(&mut self, kind: u32) -> Result<u32, Error<Self::Error>> {
        if let Some(&held) = self.types.get(&kind) {
            return Ok(held);
        }
        let read = self.linked.types[kind as usize].clone();
        let written = self.func_type(read)?;
        self.written.ty().func_type(&written);
        let number = self.types.len() as u32;
        self.types.insert(kind, number);

        Ok(number)
    }

    fn function_index(&mut self, function: u32) -> Result<u32, Error<Self::Error>> {
        Ok(self.functions[&function])
    }

    fn global_index(&mut self, global: u32) -> Result<u32, Error<Self::Error>> {
        let Some(taken) = &mut self.globals else { return Ok(global) };
        let held = taken.iter().position(|&one| one == global).unwrap_or_else(|| {
            taken.push(global);

            taken.len() - 1
        });

        Ok(held as u32)
    }
}

/// The name a function or a global goes by between the modules.
fn shared_name(kind: char, mut number: u32) -> String {
    let mut name = vec![kind];
    loop {
        name.push(char::from_digit(number % 36, 36).unwrap_or('0'));
        number /= 36;
        if number == 0 {
            return name.into_iter().collect();
        }
    }
}

/// Splits `module`, which lld linked with the names of its functions and its data, into the files of `sets`.
///
/// # Errors
///
/// Returns what in the module is not as lld writes it.
pub fn split(module: &[u8], sets: &Sets) -> Result<Pages, String> {
    let linked = Linked::read(module)?;
    let given = linked.given.len() as u32;
    // The module of each function: 0 for the program, and one more than its set's number for a part.
    let mut homes: Vec<usize> = (0..linked.functions.len() as u32)
        .map(|place| {
            // LLVM writes the name of a private function after a mark.
            let name = linked.function_names.get(&(given + place)).map(|name| name.strip_prefix(".L").unwrap_or(name));

            name.and_then(|name| sets.functions.get(name)).map_or(0, |set| set + 1)
        })
        .collect();
    let calls = (0..linked.functions.len()).map(|function| linked.calls(function)).collect::<Result<Vec<_>, _>>()?;
    let mut data_homes: Vec<usize> = (0..linked.data.len() as u32)
        .map(|place| {
            let name = linked.data_names.get(&place).and_then(|name| name.strip_prefix(DATA));

            name.and_then(|name| name.split('.').next()?.parse::<usize>().ok()).map_or(0, |set| set + 1)
        })
        .collect();
    fold(&linked, sets, &mut homes, &mut data_homes);

    let mut order: Vec<usize> =
        (1..=sets.pages.len()).filter(|home| homes.contains(home) || data_homes.contains(home)).collect();
    // A part's functions call those of a set that holds all of its pages, which is loaded first.
    order.sort_by_key(|home| std::cmp::Reverse(sets.pages[home - 1].len()));
    let mut wanted = BTreeSet::new();
    for (function, called) in calls.iter().enumerate() {
        let other = |one: &&u32| **one >= given && homes[(**one - given) as usize] != homes[function];
        wanted.extend(called.iter().filter(other).copied());
    }
    for (function, called) in calls.iter().enumerate().filter(|(function, _)| homes[*function] == 0) {
        if let Some(one) = called.iter().find(|one| **one >= given && homes[(**one - given) as usize] != 0) {
            let name = |one: u32| linked.function_names.get(&one).copied().unwrap_or_default();

            return Err(told(format!("{} calls {}", name(function as u32 + given), name(*one))));
        }
    }
    let write = |home| write(&linked, home, &homes, &data_homes, &calls, &wanted);

    Ok(Pages {
        program: write(0)?,
        parts: order
            .into_iter()
            .map(|home| Ok(Part { pages: sets.pages[home - 1].clone(), module: write(home)? }))
            .collect::<Result<_, String>>()?,
    })
}

/// Gives every page the code of a set of pages that is worth no file of its own, with what that code names.
fn fold(linked: &Linked<'_>, sets: &Sets, homes: &mut [usize], data_homes: &mut [usize]) {
    let mut sizes = vec![0; sets.pages.len() + 1];
    for (function, home) in homes.iter().enumerate() {
        sizes[*home] += linked.bodies[function].as_bytes().len();
    }
    for ((_, bytes), home) in linked.data.iter().zip(data_homes.iter()) {
        sizes[*home] += bytes.len();
    }
    let small = |home: &usize| sizes[*home] < WORTH && sets.pages[home - 1].len() > 1;
    let mut left: Vec<usize> = (1..sizes.len()).filter(small).collect();
    let mut folded: BTreeSet<usize> = left.iter().copied().collect();
    while let Some(home) = left.pop() {
        for (_, other) in sets.names.range((home - 1, 0)..(home, 0)) {
            if folded.insert(other + 1) {
                left.push(other + 1);
            }
        }
    }
    for home in homes.iter_mut().chain(data_homes) {
        if folded.contains(home) {
            *home = 0;
        }
    }
}

/// Writes the module `home`, which gives the others each function of its own that `wanted` names.
fn write(
    linked: &Linked<'_>,
    home: usize,
    homes: &[usize],
    data_homes: &[usize],
    calls: &[BTreeSet<u32>],
    wanted: &BTreeSet<u32>,
) -> Result<Vec<u8>, String> {
    let given = linked.given.len() as u32;
    let own: Vec<usize> = (0..homes.len()).filter(|function| homes[*function] == home).collect();
    let taken: BTreeSet<u32> = own
        .iter()
        .flat_map(|function| &calls[*function])
        .copied()
        .filter(|one| *one < given || homes[(*one - given) as usize] != home)
        .collect();
    let mut functions: HashMap<u32, u32> = HashMap::default();
    for function in taken.iter().copied().chain(own.iter().map(|function| *function as u32 + given)) {
        let number = functions.len() as u32;
        functions.insert(function, number);
    }
    let mut numbers = Numbers {
        linked,
        types: BTreeMap::new(),
        written: TypeSection::new(),
        functions,
        globals: (home != 0).then(Vec::new),
    };

    let (mut imports, mut kinds, mut code) = (ImportSection::new(), FunctionSection::new(), CodeSection::new());
    for &function in &taken {
        if let Some(&(kind, module, name)) = linked.given.get(function as usize) {
            imports.import(module, name, EntityType::Function(numbers.type_index(kind).map_err(told)?));
        } else {
            let kind = numbers.type_index(linked.functions[(function - given) as usize]).map_err(told)?;
            imports.import(SHARED, &shared_name('f', function), EntityType::Function(kind));
        }
    }
    for &function in &own {
        kinds.function(numbers.type_index(linked.functions[function]).map_err(told)?);
        numbers.parse_function_body(&mut code, linked.bodies[function].clone()).map_err(told)?;
    }

    let mut exports = ExportSection::new();
    let (mut tables, mut memories, mut globals) = (TableSection::new(), MemorySection::new(), GlobalSection::new());
    let table = TableType {
        element_type: RefType::FUNCREF,
        table64: false,
        minimum: if home == 0 { linked.table } else { 0 },
        maximum: None,
        shared: false,
    };
    let memory = MemoryType {
        minimum: if home == 0 { linked.memory } else { 0 },
        maximum: None,
        memory64: false,
        shared: false,
        page_size_log2: None,
    };
    if home == 0 {
        tables.table(table);
        memories.memory(memory);
        for global in &linked.globals {
            let kind = numbers.global_type(global.ty).map_err(told)?;
            globals.global(kind, &numbers.const_expr(global.init_expr.clone()).map_err(told)?);
        }
        if homes.iter().chain(data_homes).any(|home| *home != 0) {
            exports.export(TABLE, ExportKind::Table, 0);
            for (number, _) in linked.globals.iter().enumerate().filter(|(_, global)| global.ty.mutable) {
                exports.export(&shared_name('g', number as u32), ExportKind::Global, number as u32);
            }
        }
    } else {
        imports.import(SHARED, MEMORY, EntityType::Memory(memory));
        imports.import(SHARED, TABLE, EntityType::Table(table));
        for global in numbers.globals.take().unwrap_or_default() {
            let kind = numbers.global_type(linked.globals[global as usize].ty).map_err(told)?;
            imports.import(SHARED, &shared_name('g', global), EntityType::Global(kind));
        }
    }
    for &function in wanted.iter().filter(|one| homes[(**one - given) as usize] == home) {
        exports.export(&shared_name('f', function), ExportKind::Func, numbers.functions[&function]);
    }

    for export in &linked.exports {
        let (kind, index) = match export.kind {
            wasmparser::ExternalKind::Func if homes[(export.index - given) as usize] == home => {
                (ExportKind::Func, numbers.functions[&export.index])
            }
            wasmparser::ExternalKind::Global if home == 0 => (ExportKind::Global, export.index),
            wasmparser::ExternalKind::Memory if home == 0 => (ExportKind::Memory, export.index),
            _ => continue,
        };
        exports.export(export.name, kind, index);
    }

    let mut elements = ElementSection::new();
    let mut run: Vec<u32> = Vec::new();
    let mut first = 0;
    let places = linked.placed.iter().filter(|(_, function)| homes[(**function - given) as usize] == home);
    for (&place, function) in places {
        if !run.is_empty() && place != first + run.len() as u32 {
            elements.active(None, &ConstExpr::i32_const(first as i32), Elements::Functions(run.as_slice().into()));
            run.clear();
        }
        if run.is_empty() {
            first = place;
        }
        run.push(numbers.functions[function]);
    }
    if !run.is_empty() {
        elements.active(None, &ConstExpr::i32_const(first as i32), Elements::Functions(run.as_slice().into()));
    }

    // Data that stands beside other data of the module's is one piece, with the zeros between the two.
    let mut pieces: Vec<(usize, u32, Vec<u8>)> = Vec::new();
    let mut places: Vec<usize> = (0..linked.data.len()).collect();
    places.sort_by_key(|place| linked.data[*place].0);
    for place in places {
        let (at, bytes) = linked.data[place];
        match pieces.last_mut() {
            Some((held, first, piece))
                if *held == data_homes[place] && at - (*first + piece.len() as u32) <= 2 * size_of::<u64>() as u32 =>
            {
                piece.resize((at - *first) as usize, 0);
                piece.extend_from_slice(bytes);
            }
            _ => pieces.push((data_homes[place], at, bytes.to_vec())),
        }
    }
    let mut data = DataSection::new();
    for (_, at, piece) in pieces.into_iter().filter(|(held, ..)| *held == home) {
        data.active(0, &ConstExpr::i32_const(at as i32), piece);
    }

    let mut module = wasm_encoder::Module::new();
    module.section(&numbers.written);
    module.section(&imports);
    module.section(&kinds);
    if home == 0 {
        module.section(&tables).section(&memories).section(&globals);
    }
    module.section(&exports);
    module.section(&elements).section(&code).section(&data);

    Ok(module.finish())
}
