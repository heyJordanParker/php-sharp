//! Splits a program into parts that each compile on their own: the functions of a few files, or what the whole program
//! shares. Each part has a key that says all its code comes from, so a part whose key an earlier build wrote is that
//! build's object.

use std::cell::RefCell;
use std::fmt::Write;

use mago_hash::HashMap;
use rayon::prelude::*;
use xxhash_rust::xxh3::Xxh3;

use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::text_hash;
use crate::order::identity;
use crate::package::Numbers;
use crate::package::Offsets;
use crate::package::shift_class;
use crate::package::statements;

/// How much code a part holds, as the length of the text that says what it is, and how many parts there are at most.
const PART: usize = 60_000;
const MOST: usize = 256;

/// The parts of a program.
pub(crate) struct Parts {
    /// The symbol of each function, which stays as it is when other code changes.
    pub(crate) functions: Vec<String>,
    /// The symbol of each class.
    pub(crate) classes: Vec<String>,
    /// Each part's functions, and the key of all its code comes from.
    pub(crate) parts: Vec<(Vec<usize>, [u8; 16])>,
    /// The key of what the parts share.
    pub(crate) shared: [u8; 16],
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

/// What code outside of a function depends on of it: what it takes and gives.
fn taken(function: &Function) -> String {
    format!(
        "{:?}{:?}{}{:?}",
        &function.locals[..function.parameters],
        function.returns,
        function.asynchronous,
        function.yields
    )
}

/// What code that names a class depends on of it, besides its symbol.
fn laid_out(class: &Class) -> String {
    format!(
        "{}{:?}{:?}{}{:?}{}{}{}",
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
            let before = seen.entry(name.clone()).or_insert(0);
            *before += 1;
            if *before == 1 { name } else { format!("{name}.{}", *before - 1) }
        })
        .collect()
}

impl Parts {
    /// The parts of `program`, or nothing when its code can't be split: when it runs a `parallel()`, whose copies any
    /// code may ask for. `settings` are those of a web program, and `compiler` names the compiler that writes the code.
    pub(crate) fn of(program: &Program, settings: Option<&[u8]>, compiler: &[u8]) -> Option<Self> {
        let count = program.classes.len();
        let bodies: Vec<Said> = program
            .functions
            .par_iter()
            .map(|function| {
                let named = Named::default();
                let mut function = function.clone();
                statements(&mut function.body, Offsets::by(&named, count));

                said(named, &function)
            })
            .collect();
        let classes: Vec<Said> = program
            .classes
            .par_iter()
            .map(|class| {
                let named = Named::default();
                let mut class = class.clone();
                shift_class(&mut class, Offsets::by(&named, count));

                said(named, &class)
            })
            .collect();
        if program.functions.par_iter().any(|function| runs_parallel(&function.body)) {
            return None;
        }

        let class_symbols =
            each_once(program.classes.iter().map(|class| String::from_utf8_lossy(&class.name).into_owned()));
        let function_symbols = function_symbols(program, &bodies);

        // What every function's code may depend on of the whole program.
        let mut whole = Hashed::default();
        whole.hash.update(compiler);
        whole.hash.update(&[
            u8::from(settings.is_some()),
            u8::from(program.classes.iter().any(|class| class.numbered)),
            u8::from(program.classes.iter().any(|class| class.shared)),
            u8::from(crate::llvm::closes(program)),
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
            .map(|(class, symbol)| named_hash(symbol, &laid_out(class)))
            .collect();
        let named = |hash: &mut Xxh3, said: &Said| {
            hash.update(&said.hash);
            for class in &said.classes {
                hash.update(&layouts[*class].to_be_bytes());
            }
            for function in &said.functions {
                hash.update(&signatures[*function].to_be_bytes());
            }
        };

        let length: usize = bodies.iter().map(|body| body.length).sum();
        let count = (length / PART).next_power_of_two().clamp(1, MOST);
        let mut held: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (id, function) in program.functions.iter().enumerate() {
            held[file_hash(function, &function_symbols[id]) as usize % count].push(id);
        }
        // A test of a class by its name asks each class of the program.
        let asks_every_class: Vec<bool> =
            program.functions.par_iter().map(|function| asks_every_class(&function.body)).collect();
        let parts = held
            .into_par_iter()
            .filter(|functions| !functions.is_empty())
            .map(|functions| {
                let mut hash = Xxh3::new();
                hash.update(&whole.done());
                for id in &functions {
                    hash.update(&signatures[*id].to_be_bytes());
                    named(&mut hash, &bodies[*id]);
                }
                if functions.iter().any(|id| asks_every_class[*id]) {
                    for (class, layout) in program.classes.iter().zip(&layouts) {
                        hash.update(&layout.to_be_bytes());
                        hash.update(format!("{}{:?}", class.interface, class.above).as_bytes());
                    }
                }

                (functions, hash.digest128().to_be_bytes())
            })
            .collect();

        let mut shared = Xxh3::new();
        shared.update(&whole.done());
        shared.update(settings.unwrap_or_default());
        for (said, layout) in classes.iter().zip(&layouts) {
            shared.update(&layout.to_be_bytes());
            named(&mut shared, said);
        }
        for signature in &signatures {
            shared.update(&signature.to_be_bytes());
        }
        shared.update(format!("{:?}{:?}{:?}", program.main, program.worker, program.facts).as_bytes());
        for (class, field) in
            program.classes.iter().flat_map(|class| class.properties.iter().map(move |held| (class, held)))
        {
            shared.update(format!("{}{field:?}", class.fields.len()).as_bytes());
        }

        Some(Self {
            functions: function_symbols,
            classes: class_symbols,
            parts,
            shared: shared.digest128().to_be_bytes(),
        })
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
fn function_symbols(program: &Program, bodies: &[Said]) -> Vec<String> {
    let mut hashes: Vec<Option<u64>> = program
        .functions
        .iter()
        .map(|function| {
            let sited = function.body.iter().any(|statement| matches!(statement, Statement::Line(_)));

            sited.then(|| identity(function))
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
