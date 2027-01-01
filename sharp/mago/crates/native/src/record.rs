//! What a compile keeps of a program, so the next one compiles only the files of the app that an edit changed.
//!
//! An edit of a method's body leaves everything another file reads of its file as it was. So the next compile lowers
//! the edited file alone, against the tables of what each file declares, and finds that its code names what it named
//! before. Anything else it finds is no error: it gives nothing, and the program compiles from all its files.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::PoisonError;

use mago_hash::HashMap;
use rayon::prelude::*;
use serde::Deserialize;
use serde::Serialize;

use crate::front::Bound;
use crate::front::Declared;
use crate::front::Lowered;
use crate::front::Specialization;
use crate::front::Tables;
use crate::mir::Class;
use crate::mir::Exception;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Program;
use crate::mir::Type;
use crate::mir::Unset;
use crate::order;
use crate::order::CLASS;
use crate::order::FUNCTION;
use crate::order::Owner;
use crate::package::Numbers;
use crate::package::Offsets;
use crate::package::shift_class;
use crate::package::statements;
use crate::parts::Parts;
use crate::parts::exact;

/// How many files a thread reads at the least, which takes longer than the thread takes to wake.
pub(crate) const READ_TOGETHER: usize = 16;

/// What a program is compiled from.
#[derive(Debug, Serialize, Deserialize)]
pub struct Inputs {
    /// The hash of all but the text of the app's own files.
    pub others: [u8; 16],
    pub sources: Vec<Source>,
    /// The full name of each class of the app.
    pub classes: Vec<Vec<u8>>,
    /// The libraries that files beside the app's own name a function of, as [`Source::libraries`] says them.
    pub libraries: u8,
}

/// A file of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub name: Vec<u8>,
    pub hash: [u8; 16],
    /// The hash of what it declares, or nothing where no hash says all of that.
    pub declarations: Option<[u8; 16]>,
    /// The hash of the classes of the standard library it names.
    pub named: [u8; 16],
    /// A bit for each library it names a function of.
    pub libraries: u8,
}

/// What the compiles since a [`Record`] was written changed in it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Edits {
    /// The hash of the record's bytes.
    pub record: [u8; 16],
    pub sources: BTreeMap<usize, Source>,
    /// The key of each part that was written again.
    pub parts: BTreeMap<usize, [u8; 16]>,
}

impl Edits {
    /// The edits as a file keeps them.
    #[must_use]
    pub fn write(&self) -> Option<Vec<u8>> {
        bincode::serde::encode_to_vec(self, bincode::config::standard()).ok()
    }

    /// What [`Self::write`] wrote.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<Self> {
        bincode::serde::borrow_decode_from_slice(bytes, bincode::config::standard()).ok().map(|(edits, _)| edits)
    }
}

/// A program as its last compile left it, without the code of its functions.
#[derive(Debug, Serialize, Deserialize)]
pub struct Record {
    pub inputs: Inputs,
    files: Vec<File>,
    used: BTreeSet<Specialization>,
    classes: Vec<Outline>,
    functions: Vec<Signature>,
    /// The number of the first class and of the first function that lowering added, and how many of each it added.
    first: [usize; 2],
    added: [usize; 2],
    /// What each of those is, with all it names.
    exact: [Vec<u128>; 2],
    parts: Parts,
}

/// What a file of the program declares, and what its code names.
#[derive(Debug, Serialize, Deserialize)]
struct File {
    name: Vec<u8>,
    declares: Declares,
    used: BTreeSet<Specialization>,
    /// The functions its own declarations have, and the classes and functions that lowering it added, as its code
    /// comes to them.
    own: Vec<usize>,
    found: [Vec<usize>; 2],
    /// Whether its code runs a `finally` as it stops, as [`crate::llvm::closes`] says it of a program.
    closes: bool,
}

/// What one file declares and binds, as the bytes a file keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Declares(#[serde(with = "whole")] Vec<u8>);

/// Bytes that are written and read in one copy.
mod whole {
    use serde::Deserialize;
    use serde::Deserializer;
    use serde::Serializer;

    pub(super) fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub(super) fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        <&[u8]>::deserialize(deserializer).map(<[u8]>::to_vec)
    }
}

impl Declares {
    /// None for a declaration that holds what no file keeps.
    #[must_use]
    pub fn of(declared: &[Declared], bound: &[Bound]) -> Option<Self> {
        bincode::serde::encode_to_vec((declared, bound), bincode::config::standard()).ok().map(Self)
    }

    fn read(&self) -> Option<(Vec<Declared>, Vec<Bound>)> {
        bincode::serde::borrow_decode_from_slice(&self.0, bincode::config::standard()).ok().map(|(held, _)| held)
    }
}

/// What the code of a part reads of a class.
#[derive(Debug, Serialize, Deserialize)]
struct Outline {
    name: Vec<u8>,
    fields: Vec<Type>,
    late: Vec<Unset>,
    cases: usize,
    exception: Option<Exception>,
    above: Vec<Vec<u8>>,
    /// Whether it is numbered, shared, cyclic and an interface.
    facts: [bool; 4],
}

impl Outline {
    fn of(class: &Class) -> Self {
        Self {
            name: class.name.clone(),
            fields: kinds(&class.fields),
            late: class.late.clone(),
            cases: class.cases.len(),
            exception: class.exception,
            above: class.above.clone(),
            facts: [class.numbered, class.shared, class.cyclic, class.interface],
        }
    }

    fn class(&self) -> Class {
        let [numbered, shared, cyclic, interface] = self.facts;

        Class {
            name: self.name.clone(),
            fields: self.fields.clone(),
            late: self.late.clone(),
            cases: vec![Vec::new(); self.cases],
            exception: self.exception,
            above: self.above.clone(),
            numbered,
            shared,
            cyclic,
            interface,
            methods: Vec::new(),
            destructs: false,
            properties: Vec::new(),
            inherited: Vec::new(),
            parent: Vec::new(),
            restricted: Vec::new(),
            signatures: Vec::new(),
            uses: Vec::new(),
            json: None,
            writes: None,
            keyed: None,
            value: None,
        }
    }
}

/// The types as code is written from them: the number of a function's type or a tuple's is the front end's alone.
fn kinds(types: &[Type]) -> Vec<Type> {
    types
        .iter()
        .map(|kind| if matches!(kind, Type::Function(_) | Type::Tuple(_)) { Type::Object } else { *kind })
        .collect()
}

/// What code that calls a function reads of it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Signature {
    name: Vec<u8>,
    parameters: Vec<Type>,
    returns: Option<Type>,
    asynchronous: bool,
    yields: Option<Type>,
}

impl Signature {
    fn of(function: &Function) -> Self {
        let kind = |kind: Option<Type>| kind.map(|kind| kinds(&[kind])[0]);

        Self {
            name: function.name.clone(),
            parameters: kinds(&function.locals[..function.parameters]),
            returns: kind(function.returns),
            asynchronous: function.asynchronous,
            yields: kind(function.yields),
        }
    }

    fn function(&self) -> Function {
        Function {
            name: self.name.clone(),
            parameters: self.parameters.len(),
            locals: self.parameters.clone(),
            returns: self.returns,
            asynchronous: self.asynchronous,
            yields: self.yields,
            body: Vec::new(),
        }
    }
}

/// Gives what one file's lowering added the numbers it has in the whole program.
struct Recorded<'record> {
    first: [usize; 2],
    found: &'record [Vec<usize>; 2],
}

impl Recorded<'_> {
    fn number(&self, of: usize, held: usize) -> usize {
        held.checked_sub(self.first[of]).and_then(|place| self.found[of].get(place).copied()).unwrap_or(held)
    }
}

impl Numbers for Recorded<'_> {
    fn class(&self, class: usize) -> usize {
        self.number(CLASS, class)
    }

    fn function(&self, function: usize) -> usize {
        self.number(FUNCTION, function)
    }
}

/// A file as a compile lowered it: its name, what it declares, and what its code uses.
#[derive(Debug)]
pub struct Compiled {
    pub name: Vec<u8>,
    pub declares: Declares,
    pub used: BTreeSet<Specialization>,
}

impl Record {
    /// The record of `program`, whose parts are `parts`, from its files in the order `tables` numbered them, with the
    /// file each function is of.
    #[must_use]
    pub fn new(
        inputs: Inputs,
        program: &Program,
        tables: &Tables,
        files: Vec<Compiled>,
        used: BTreeSet<Specialization>,
        owners: &[Owner],
        parts: Parts,
    ) -> Self {
        let first = tables.first_added();
        let added = [program.classes.len() - first[CLASS], owners.len() - first[FUNCTION]];
        let (added_classes, added_functions) =
            (&program.classes[first[CLASS]..], &program.functions[first[FUNCTION]..first[FUNCTION] + added[FUNCTION]]);
        let mut own: HashMap<u64, Vec<usize>> = HashMap::default();
        for (id, owner) in owners.iter().enumerate().take(first[FUNCTION]) {
            if let Some(owner) = owner {
                own.entry(*owner).or_default().push(id);
            }
        }
        let files = files
            .into_par_iter()
            .map(|file| {
                let owner = order::owner(&file.name);
                let own = owner.and_then(|owner| own.get(&owner).cloned()).unwrap_or_default();
                let mut functions: Vec<Function> = own.iter().map(|id| program.functions[*id].clone()).collect();
                let found = order::add(
                    first,
                    &mut Vec::new(),
                    &mut functions,
                    &mut [],
                    (&mut [], &mut []),
                    (added_classes, added_functions),
                    &mut vec![owner; own.len()],
                );
                let closes = functions.iter().any(crate::llvm::closes_as_it_stops);
                let [classes, functions] = found;
                let found = [
                    classes.into_iter().map(|place| first[CLASS] + place).collect(),
                    functions.into_iter().map(|place| first[FUNCTION] + place).collect(),
                ];

                File { name: file.name, declares: file.declares, used: file.used, own, found, closes }
            })
            .collect();

        Self {
            inputs,
            files,
            used,
            classes: program.classes.iter().map(Outline::of).collect(),
            functions: program.functions.iter().map(Signature::of).collect(),
            first,
            added,
            exact: [
                added_classes.par_iter().map(|class| exact::class(class, program.classes.len())).collect(),
                added_functions.par_iter().map(|function| exact::function(function, program.classes.len())).collect(),
            ],
            parts,
        }
    }

    /// What all the files declare and bind, and the specializations they use.
    #[must_use]
    pub fn declares(&self) -> Option<(Vec<Declared>, Vec<Bound>)> {
        let all: Vec<_> = self
            .files
            .par_iter()
            .with_min_len(READ_TOGETHER)
            .map(|file| file.declares.read())
            .collect::<Option<_>>()?;
        let (declared, bound): (Vec<_>, Vec<_>) = all.into_iter().unzip();

        Some((declared.into_iter().flatten().collect(), bound.into_iter().flatten().collect()))
    }

    #[must_use]
    pub const fn used(&self) -> &BTreeSet<Specialization> {
        &self.used
    }

    #[must_use]
    pub const fn parts(&self) -> &Parts {
        &self.parts
    }

    /// The key of the part at `place`.
    #[must_use]
    pub fn key(&self, place: usize) -> [u8; 16] {
        self.parts.parts[place].key
    }

    /// Takes the key a later compile gave the part at `place`. None where there is no such part.
    #[must_use]
    pub fn rekey(&mut self, place: usize, key: [u8; 16]) -> Option<()> {
        self.parts.parts.get_mut(place)?.key = key;

        Some(())
    }

    /// The record as a file keeps it.
    #[must_use]
    pub fn write(&self) -> Option<Vec<u8>> {
        bincode::serde::encode_to_vec(self, bincode::config::standard()).ok()
    }

    /// What [`Self::write`] wrote.
    #[must_use]
    pub fn read(bytes: &[u8]) -> Option<Self> {
        bincode::serde::borrow_decode_from_slice(bytes, bincode::config::standard()).ok().map(|(record, _)| record)
    }

    /// The place of the file `name` among the files, when it declares `declares` as it did.
    #[must_use]
    pub fn place(&self, name: &[u8], declares: &Declares) -> Option<usize> {
        self.files.iter().position(|file| file.name == name && file.declares == *declares)
    }

    /// The program with the code of `files` alone, each lowered over `tables` and named by its place, and the parts of
    /// that code, whose keys the record then holds.
    ///
    /// # Errors
    ///
    /// Returns what a file's code names that it did not.
    pub fn again(
        &mut self,
        tables: &Tables,
        files: Vec<(usize, Lowered)>,
    ) -> Result<(Program, Vec<usize>), &'static str> {
        if tables.first_added() != self.first {
            return Err("the files declare something else");
        }
        let mut program = Program {
            classes: self.classes.iter().map(Outline::class).collect(),
            functions: self.functions.iter().map(Signature::function).collect(),
            main: FunctionId(0),
            facts: Vec::new(),
            worker: None,
        };
        let added = tables.added().lock().unwrap_or_else(PoisonError::into_inner);
        let added = (added.classes.as_slice(), added.written());
        let count = program.classes.len();
        let mut changed = Vec::new();
        for (place, lowered) in files {
            let file = &self.files[place];
            if lowered.used != file.used || !lowered.plain.is_empty() {
                return Err("a file uses another generic class or plain PHP");
            }
            let mut functions = lowered.functions;
            functions.sort_by_key(|(id, _)| id.0);
            if !functions.iter().map(|(id, _)| id.0).eq(file.own.iter().copied()) {
                return Err("a file holds other functions");
            }
            let mut functions: Vec<Function> = functions.into_iter().map(|(_, function)| function).collect();
            let mut classes = Vec::new();
            let none = (&mut [][..], &mut [][..]);
            let found = order::add(
                self.first,
                &mut classes,
                &mut functions,
                &mut [],
                none,
                (added.0, &added.1),
                &mut vec![lowered.owner; file.own.len()],
            );
            if [found[CLASS].len(), found[FUNCTION].len()] != [file.found[CLASS].len(), file.found[FUNCTION].len()] {
                return Err("a file's code makes other lambdas or classes");
            }
            let numbers = Recorded { first: self.first, found: &file.found };
            let offsets = Offsets::by(&numbers, self.first[CLASS] + added.0.len());
            for (class, id) in classes.iter_mut().zip(&file.found[CLASS]) {
                shift_class(class, offsets);
                // Code that several files use is named by the first of them that does.
                let recorded = &self.classes[*id].name;
                if order::kind(&class.name) == order::kind(recorded) {
                    class.name.clone_from(recorded);
                }
                if exact::class(class, count) != self.exact[CLASS][id - self.first[CLASS]] {
                    return Err("a file's code makes another class");
                }
            }
            if functions.iter().any(crate::llvm::closes_as_it_stops) != file.closes {
                return Err("a file's code runs another `finally` as it stops");
            }
            let part = self.parts.of_file(lowered.owner);
            for (mut function, id) in functions.into_iter().zip(file.own.iter().chain(&file.found[FUNCTION])) {
                statements(&mut function.body, offsets);
                let recorded = &self.functions[*id].name;
                if *id >= self.first[FUNCTION] && order::kind(&function.name) == order::kind(recorded) {
                    function.name.clone_from(recorded);
                }
                if Signature::of(&function) != self.functions[*id] {
                    return Err("a function takes or gives something else");
                }
                if part.is_some_and(|part| self.parts.parts[part].functions.contains(id)) {
                    program.functions[*id] = function;
                } else if exact::function(&function, count) != self.exact[FUNCTION][id - self.first[FUNCTION]] {
                    return Err("code that several files use is another");
                }
            }
            changed.extend(part);
        }
        for part in &changed {
            self.parts.key(&program, *part).ok_or("a file runs a `parallel()`")?;
        }

        Ok((program, changed))
    }
}
