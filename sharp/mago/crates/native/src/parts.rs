//! Splits a program into parts that each compile on their own: the functions of a few files, or what all share.
//!
//! Each part has a key that says all its code comes from, so a part whose key an earlier build wrote is that
//! build's object.

#![allow(clippy::big_endian_bytes, reason = "a key is the bytes of a number, in the order its name is written in")]

use std::cell::RefCell;
use std::fmt::Write;

use mago_hash::HashMap;
use rayon::prelude::*;
use serde::Deserialize;
use serde::Serialize;
use xxhash_rust::xxh3::Xxh3;

use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::text_hash;
use crate::order::Owner;
use crate::order::identity;
use crate::package::Numbers;
use crate::package::Offsets;
use crate::package::shift_class;
use crate::package::statements;

/// How much code a part of no file of the app holds, as the length of the text that says what it is, and how many of
/// those parts there are at most.
const PART: usize = 15_000;
const MOST: usize = 256;

/// The parts of a program.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Parts {
    /// The symbol of each function, which stays as it is when other code changes.
    pub(crate) functions: Vec<String>,
    /// The symbol of each class.
    pub(crate) classes: Vec<String>,
    #[allow(clippy::struct_field_names, reason = "the parts beside what says what they hold")]
    pub(crate) parts: Vec<Part>,
    /// The key of what the parts share.
    pub(crate) shared: [u8; 16],
    /// Whether the program closes, as [`crate::llvm::closes`] says.
    pub(crate) closes: bool,
    /// The hash of what the code of every function may depend on of the whole program.
    whole: [u8; 16],
    /// The hash of each function as code that calls it reads it, and of each class as code that names it does.
    signatures: Vec<u128>,
    layouts: Vec<u128>,
    /// The hash of all that code which asks for a class by its name reads.
    every_class: u128,
}

/// The functions of one part, and the key of all its code comes from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Part {
    pub(crate) functions: Vec<usize>,
    pub(crate) key: [u8; 16],
    /// The file of the app whose functions they are.
    file: Owner,
}

/// What one function or class is, with each class and function it names by its place among those it names.
struct Said {
    hash: [u8; 16],
    length: usize,
    classes: Vec<usize>,
    functions: Vec<usize>,
}

/// Numbers each class and function by when it is first named.
#[derive(Default)]
struct Named {
    classes: RefCell<Vec<usize>>,
    functions: RefCell<Vec<usize>>,
}

fn place(among: &RefCell<Vec<usize>>, held: usize) -> usize {
    let mut among = among.borrow_mut();

    among.iter().position(|found| *found == held).unwrap_or_else(|| {
        among.push(held);

        among.len() - 1
    })
}

impl Numbers for Named {
    fn class(&self, class: usize) -> usize {
        place(&self.classes, class)
    }

    fn function(&self, function: usize) -> usize {
        place(&self.functions, function)
    }
}

/// Takes the hash and the length of what is written to it.
#[derive(Default)]
struct Hashed {
    hash: Xxh3,
    length: usize,
}

impl Write for Hashed {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.hash.update(text.as_bytes());
        self.length += text.len();

        Ok(())
    }
}

impl Hashed {
    fn done(&self) -> [u8; 16] {
        self.hash.digest128().to_be_bytes()
    }
}

#[allow(clippy::use_debug, reason = "the derived text says every field, and only its hash stays")]
fn said(named: Named, held: &dyn std::fmt::Debug) -> Said {
    let mut hashed = Hashed::default();
    // Writing to a hash never fails.
    let _ = write!(hashed, "{held:?}");

    Said {
        hash: hashed.done(),
        length: hashed.length,
        classes: named.classes.into_inner(),
        functions: named.functions.into_inner(),
    }
}

/// What the function is, in a program of so many classes.
fn said_of(function: &Function, classes: usize) -> Said {
    let named = Named::default();
    let mut function = function.clone();
    statements(&mut function.body, Offsets::by(&named, classes));

    said(named, &function)
}

/// What the class is, in a program of so many classes.
fn said_of_class(class: &Class, classes: usize) -> Said {
    let named = Named::default();
    let mut class = class.clone();
    shift_class(&mut class, Offsets::by(&named, classes));

    said(named, &class)
}

/// The hash of a class or a function with the number of each class and function it names, in a program of so many
/// classes.
pub(crate) mod exact {
    use super::Class;
    use super::Function;
    use super::Said;
    use super::Xxh3;

    fn hash(said: &Said) -> u128 {
        let mut hash = Xxh3::new();
        hash.update(&said.hash);
        for number in said.classes.iter().chain([&usize::MAX]).chain(&said.functions) {
            hash.update(&number.to_le_bytes());
        }

        hash.digest128()
    }

    pub(crate) fn class(class: &Class, classes: usize) -> u128 {
        hash(&super::said_of_class(class, classes))
    }

    pub(crate) fn function(function: &Function, classes: usize) -> u128 {
        hash(&super::said_of(function, classes))
    }
}

/// What code outside of a function depends on of it: what it takes and gives.
pub(crate) fn taken(function: &Function) -> String {
    format!(
        "{:?}{:?}{}{:?}",
        &function.locals[..function.parameters],
        function.returns,
        function.asynchronous,
        function.yields
    )
}

/// What code that names a class depends on of it, besides its symbol. An exception's objects hold its number.
fn laid_out(class: &Class, number: usize) -> String {
    let number = class.exception.map(|_| number);

    format!(
        "{}{:?}{:?}{}{:?}{number:?}{}{}{}",
        String::from_utf8_lossy(&class.name),
        class.fields,
        class.late,
        class.cases.len(),
        class.exception,
        class.numbered,
        class.shared,
        class.cyclic,
    )
}

/// Each name, with a number after it where an earlier one is the same.
fn each_once(names: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::default();

    names
        .map(|name| {
            // An object file ends a symbol at its first zero byte, which an anonymous class's name holds.
            let name = name.replace('\0', "$");
            let before = seen.entry(name.clone()).or_insert(0);
            *before += 1;
            if *before == 1 { name } else { format!("{name}.{}", *before - 1) }
        })
        .collect()
}

impl Parts {
    /// The parts of `program`, or nothing when its code can't be split: when it runs a `parallel()`, whose copies any
    /// code may ask for. `settings` are those of a web program, and `compiler` names the compiler that writes the code.
    /// `owners` is the file of the app each function is of, which is a part of its own.
    #[must_use]
    pub fn of(program: &Program, settings: Option<&[u8]>, compiler: &[u8], owners: &[Owner]) -> Option<Self> {
        let count = program.classes.len();
        let bodies: Vec<Said> = program.functions.par_iter().map(|function| said_of(function, count)).collect();
        let classes: Vec<Said> = program.classes.par_iter().map(|class| said_of_class(class, count)).collect();
        if program.functions.par_iter().any(|function| runs_parallel(&function.body)) {
            return None;
        }

        let class_symbols =
            each_once(program.classes.iter().map(|class| String::from_utf8_lossy(&class.name).into_owned()));
        let function_symbols = function_symbols(program, &bodies, owners);

        let closes = crate::llvm::closes(program);
        // What every function's code may depend on of the whole program.
        let mut whole = Hashed::default();
        whole.hash.update(compiler);
        whole.hash.update(&[
            u8::from(settings.is_some()),
            u8::from(program.classes.iter().any(|class| class.numbered)),
            u8::from(program.classes.iter().any(|class| class.shared)),
            u8::from(closes),
        ]);
        let signatures: Vec<u128> = program
            .functions
            .par_iter()
            .zip(&function_symbols)
            .map(|(function, symbol)| named_hash(symbol, &taken(function)))
            .collect();
        let layouts: Vec<u128> = program
            .classes
            .par_iter()
            .zip(&class_symbols)
            .enumerate()
            .map(|(number, (class, symbol))| named_hash(symbol, &laid_out(class, number)))
            .collect();
        let mut every_class = Xxh3::new();
        for (class, layout) in program.classes.iter().zip(&layouts) {
            every_class.update(&layout.to_be_bytes());
            every_class.update(format!("{}{:?}", class.interface, class.above).as_bytes());
        }
        let mut all = Self {
            functions: function_symbols,
            classes: class_symbols,
            parts: Vec::new(),
            shared: [0; 16],
            closes,
            whole: whole.done(),
            signatures,
            layouts,
            every_class: every_class.digest128(),
        };

        let owner = |id: usize| owners.get(id).copied().flatten();
        let length: usize = (0..bodies.len()).filter(|id| owner(*id).is_none()).map(|id| bodies[id].length).sum();
        let count = (length / PART).next_power_of_two().clamp(1, MOST);
        let mut files: Vec<u64> = owners.iter().copied().flatten().collect();
        files.sort_unstable();
        files.dedup();
        let mut held: Vec<Vec<usize>> = vec![Vec::new(); files.len() + count];
        for (id, function) in program.functions.iter().enumerate() {
            let part = match owner(id) {
                Some(file) => files.binary_search(&file).unwrap_or_default(),
                None => files.len() + file_hash(function, &all.functions[id]) as usize % count,
            };
            held[part].push(id);
        }
        // The code of one long file would be written long after that of all the others.
        for part in held.split_off(files.len()) {
            let length: usize = part.iter().map(|id| bodies[*id].length).sum();
            let pieces = (length / PART).next_power_of_two();
            let mut split: Vec<Vec<usize>> = vec![Vec::new(); pieces];
            for id in part {
                split[text_hash(all.functions[id].as_bytes()) as usize % pieces].push(id);
            }
            held.extend(split);
        }
        all.parts = held
            .into_par_iter()
            .enumerate()
            .filter(|(_, functions)| !functions.is_empty())
            .map(|(place, functions)| {
                let key = all.hashed(program, functions.iter().map(|id| (*id, &bodies[*id])));
                let file = files.get(place).copied();

                Part { functions, key, file }
            })
            .collect();

        let mut shared = Xxh3::new();
        shared.update(&all.whole);
        shared.update(settings.unwrap_or_default());
        for (said, layout) in classes.iter().zip(&all.layouts) {
            shared.update(&layout.to_be_bytes());
            all.hash(&mut shared, said);
        }
        for signature in &all.signatures {
            shared.update(&signature.to_be_bytes());
        }
        shared.update(format!("{:?}{:?}{:?}", program.main, program.worker, program.facts).as_bytes());
        for (class, field) in
            program.classes.iter().flat_map(|class| class.properties.iter().map(move |held| (class, held)))
        {
            shared.update(format!("{}{field:?}", class.fields.len()).as_bytes());
        }
        all.shared = shared.digest128().to_be_bytes();

        Some(all)
    }

    /// Adds what `said` is to `hash`, with what code reads of each class and function it names.
    fn hash(&self, hash: &mut Xxh3, said: &Said) {
        hash.update(&said.hash);
        for class in &said.classes {
            hash.update(&self.layouts[*class].to_be_bytes());
        }
        for function in &said.functions {
            hash.update(&self.signatures[*function].to_be_bytes());
        }
    }

    /// The key of the part that holds `functions`, each with what it is.
    fn hashed<'said>(&self, program: &Program, functions: impl Iterator<Item = (usize, &'said Said)>) -> [u8; 16] {
        let mut hash = Xxh3::new();
        hash.update(&self.whole);
        let mut asks = false;
        for (id, said) in functions {
            hash.update(&self.signatures[id].to_be_bytes());
            self.hash(&mut hash, said);
            asks |= asks_every_class(&program.functions[id].body);
        }
        if asks {
            hash.update(&self.every_class.to_be_bytes());
        }

        hash.digest128().to_be_bytes()
    }

    /// The place of the part that holds the functions of the file of the app, or nothing when it has none.
    pub(crate) fn of_file(&self, file: Owner) -> Option<usize> {
        self.parts.iter().position(|part| part.file.is_some() && part.file == file)
    }

    /// Gives the part at `place` the key of the code its functions have in `program`. None when it can't be a part.
    pub(crate) fn key(&mut self, program: &Program, place: usize) -> Option<()> {
        let functions = &self.parts[place].functions;
        if functions.iter().any(|id| runs_parallel(&program.functions[*id].body)) {
            return None;
        }
        let bodies: Vec<(usize, Said)> =
            functions.iter().map(|id| (*id, said_of(&program.functions[*id], program.classes.len()))).collect();
        self.parts[place].key = self.hashed(program, bodies.iter().map(|(id, said)| (*id, said)));

        Some(())
    }
}

fn named_hash(symbol: &str, said: &str) -> u128 {
    let mut hash = Xxh3::new();
    hash.update(symbol.as_bytes());
    hash.update(&[0]);
    hash.update(said.as_bytes());

    hash.digest128()
}

/// The hash of the file the function stands in, or else of its symbol.
fn file_hash(function: &Function, symbol: &str) -> u64 {
    function
        .body
        .iter()
        .find_map(|statement| match statement {
            Statement::Line(site) => Some(text_hash(site.file.as_bytes())),
            _ => None,
        })
        .unwrap_or_else(|| text_hash(symbol.as_bytes()))
}

/// The symbol of each function: its name with a hash of the file it stands in, and for one that stands in none, of the
/// function that first names it.
fn function_symbols(program: &Program, bodies: &[Said], owners: &[Owner]) -> Vec<String> {
    let mut hashes: Vec<Option<u64>> = program
        .functions
        .iter()
        .enumerate()
        .map(|(id, function)| {
            let owner = owners.get(id).copied().flatten();
            let sited = || function.body.iter().any(|statement| matches!(statement, Statement::Line(_)));

            (owner.is_some() || sited()).then(|| identity(function, owner))
        })
        .collect();
    let mut queue: Vec<usize> = (0..hashes.len()).filter(|id| hashes[*id].is_some()).collect();
    let mut next = 0;
    while let Some(&id) = queue.get(next) {
        next += 1;
        let by = hashes[id].unwrap_or_default();
        for &function in &bodies[id].functions {
            if hashes[function].is_none() {
                let name = &program.functions[function].name;
                hashes[function] = Some(text_hash(&[&by.to_be_bytes(), name.as_slice()].concat()));
                queue.push(function);
            }
        }
    }

    each_once(program.functions.iter().zip(hashes).map(|(function, hash)| {
        // The mark keeps a method's symbol apart from each of sharp/runtime's and of C's.
        format!("{}@{:08x}", String::from_utf8_lossy(&function.name), hash.unwrap_or_default() as u32)
    }))
}

/// Whether the code runs a `parallel()`.
fn runs_parallel(body: &[Statement]) -> bool {
    crate::llvm::borrow::holds(body, &|expression| matches!(expression, Expression::Parallel(..)))
}

/// Whether the code asks whether an object is of a class it names as text.
fn asks_every_class(body: &[Statement]) -> bool {
    crate::llvm::borrow::holds(body, &|expression| matches!(expression, Expression::InstanceOf(..)))
}
