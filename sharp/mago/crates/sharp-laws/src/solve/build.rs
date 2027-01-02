//! Builds each command's terms through Z3's API, with one datatype for each instance of `Res`, `Option` and `Map`.

#![allow(unsafe_code)]
// Each block makes one term by a few calls of Z3's API.
#![allow(clippy::multiple_unsafe_ops_per_block, clippy::wildcard_imports)]
#![allow(clippy::similar_names, clippy::missing_asserts_for_indexing, clippy::needless_collect)]

use mago_hash::HashMap;
use mago_hash::HashMapExt as _;
use mago_hash::HashSet;
use mago_hash::HashSetExt as _;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_uint;

use super::term;
use super::term::Term;
use crate::z3::*;

pub(crate) mod over;

use over::Filtered;
use over::Made;
use over::Over;
use over::Pair;

pub(crate) enum Answer {
    Proven,
    /// The values of the case's constants that break it.
    Broken(Vec<Value>),
    /// Why the solver gave up.
    Unknown(String),
}

/// What a question is asked for, which decides how the solver goes about it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asked {
    /// A proof, which the solver's own search finds in the fewest steps.
    Proof,
    /// Values that break the claim, which it finds once it has simplified the whole question, and where two arrays that
    /// hold the same may be two values: else it works out, for each two arrays, a place that tells them apart.
    Values,
    /// Whether the values found break the claim, where equal arrays are one.
    Confirmed,
}

/// The value of a case's constant, which lives as long as the solver's context.
#[derive(Clone)]
pub(crate) struct Value {
    pub(crate) name: String,
    /// As the solver prints it.
    pub(crate) text: String,
    term: Ptr,
}

#[derive(Clone, Copy)]
struct Constructor {
    function: Ptr,
    tester: Ptr,
}

/// What a function of a datatype reads of a value.
#[derive(Clone, Copy)]
enum Reads {
    /// Whether this constructor made it.
    Is(Ptr),
    /// The field at a place of what this constructor made.
    Field(Ptr, usize),
    /// The value of a result.
    Result(Ptr),
}

/// What a term holds that decides how a question of it is asked.
#[derive(Clone, Copy)]
struct Reach {
    /// A written text or an operation on texts. A text it only names, passes on or compares is a value as any other.
    texts: bool,
    /// A call of a recursive method.
    recursion: bool,
}

/// The kinds of Z3's own functions that [`Builder::known`] tells apart.
const TRUE: c_uint = 0x100;
const FALSE: c_uint = 0x101;
const ITE: c_uint = 0x104;
/// The kind of a `forall`, an `exists` and a `lambda`, of all terms.
const QUANTIFIER: c_int = 3;
/// The kinds of the operations on texts.
const TEXTS: std::ops::Range<c_uint> = 0x600..0x700;

/// A list as an array of its elements and a length.
#[derive(Clone, Copy)]
struct ListSort {
    element: Ptr,
    make: Ptr,
    array: Ptr,
    length: Ptr,
}

#[derive(Default)]
struct Data {
    constructors: HashMap<String, Constructor>,
    /// Each constructor's accessors, in the order of its fields.
    fields: HashMap<String, Vec<Ptr>>,
    accessors: HashMap<String, Ptr>,
}

#[derive(Clone)]
enum Global {
    Constant(Ptr),
    Function(Ptr),
    /// A definition that does not recurse: its parameters and its body, put in the place of each call.
    Macro(Vec<Ptr>, Ptr),
    /// A definition no call has needed yet: its parameters and its body as written, built at the first call.
    Written(Term, Term, usize),
}

/// The steps each check of the proof of a fact the questions state may take.
const LEMMA_STEPS: u64 = 600_000;

/// The steps the question whether two filters of a list are one may take.
const PAIR_STEPS: u64 = 25_000;

/// Ends the name of the constructor [`Builder::declare`] adds, which no value of a program has.
pub(crate) const BASE: &str = "!none";

/// The operations that build a list or a map from others.
const BUILDING: [&str; 4] = ["seq.++", "seq.extract", "Map.merge", "Map.values"];

/// A name a term binds.
struct Bound {
    name: String,
    value: Ptr,
    /// Which binding it is of all: it has the names bound below it, so it also says what each name is.
    at: usize,
}

type Rows = Vec<(String, Vec<(String, Term)>)>;

/// A datatype to declare: its name, the sort that stands for it until then, its constructors, and the sorts its
/// generic parameters stand for.
struct Pending {
    name: String,
    forward: Ptr,
    rows: Rows,
    parameters: HashMap<String, Term>,
}

extern "C" fn ignore(_: Ptr, _: c_int) {}

/// One thread's context of Z3, which each of its solvers shares.
pub(crate) struct Context(Ptr, std::cell::Cell<u32>);

impl Context {
    pub(crate) fn new() -> Context {
        // SAFETY: each handle comes from the call that makes it.
        unsafe {
            let config = Z3_mk_config();
            Z3_set_param_value(config, c"model".as_ptr(), c"true".as_ptr());
            let c = Z3_mk_context(config);
            Z3_del_config(config);
            Z3_set_error_handler(c, Some(ignore));

            Context(c, std::cell::Cell::new(0))
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: no solver of this context outlives it.
        unsafe { Z3_del_context(self.0) };
    }
}

pub(crate) struct Builder {
    c: Ptr,
    /// This solver's own mark on each name its context keeps, apart from each earlier solver's.
    mark: u32,
    /// The steps the solver had counted when last read.
    seen: u64,
    /// Which writing out in full this is, which names its recursive methods apart, and none outside one.
    full: u32,
    fulls: u32,
    /// What each open scope asserts.
    claims: Vec<Vec<Ptr>>,
    /// What each open scope tells of the arrays it names, each asserted where a question names one of each row of names.
    tellings: Vec<Vec<(Vec<Vec<Ptr>>, Ptr)>>,
    /// The names that what is stated now is told with, and none where it is asserted in every question.
    telling: Vec<Vec<Ptr>>,
    /// In the order of their names, so a sort two names mean is always named by the first.
    sorts: BTreeMap<String, Ptr>,
    generics: HashMap<String, (Vec<String>, Term)>,
    instances: HashMap<(String, Vec<Ptr>), Ptr>,
    data: HashMap<Ptr, Data>,
    constructors: HashMap<String, Constructor>,
    /// What each test and each accessor of a datatype reads, and the function of each constructor.
    reads: HashMap<Ptr, Reads>,
    made_by: HashSet<Ptr>,
    globals: HashMap<String, Global>,
    /// The function of each method of a cycle, declared before the methods that call it.
    tied: HashMap<String, Ptr>,
    bound: Vec<Bound>,
    /// How many names were bound so far.
    bindings: usize,
    /// What each list of the command at hand was built as, with the binding it was built under, since a claim with its
    /// methods written out shares most of its parts.
    built: HashMap<(Term, usize), Ptr>,
    /// The constants the quantifiers and definitions around the term now built bind.
    binders: Vec<Ptr>,
    /// The arrays of [`Builder::array_of`] each open scope states the values of, each by what it is made of.
    stated: Vec<HashMap<Ptr, Ptr>>,
    /// The definitions whose bodies build a list or a map from others, each built again at every call, so the solver is
    /// told what the arrays of that call hold.
    builds: HashSet<String>,
    /// Each `map` and `filter` of a lambda the questions define.
    overs: HashMap<String, Over>,
    /// How each list built from others was built.
    made_of: HashMap<Ptr, Made>,
    /// The filters each open scope tells the solver of.
    filters: Vec<Vec<Filtered>>,
    /// Each two of them that filter one list.
    pairs: Vec<Vec<Pair>>,
    /// The constants each open scope declares, whose values show how a law fails.
    scopes: Vec<Vec<(String, Ptr)>>,
    /// The sorts that stand for a datatype not yet declared.
    open: HashSet<Ptr>,
    pending: Vec<Pending>,
    /// The sorts that stand for a list declared with the type it is of, each with the sort of its items.
    lists: HashMap<Ptr, Ptr>,
    /// Each list sort: an array and a length.
    listed: HashMap<Ptr, ListSort>,
    /// The function that puts a value of a sort into the sort `Unknown`.
    injections: HashMap<Ptr, Ptr>,
    /// Whether `int.text` is the digits `str.from_int` writes.
    exact_text: bool,
    /// The list sort of each element sort.
    list_of: HashMap<Ptr, Ptr>,
    /// A value of each element sort that stands where a list holds nothing.
    junk: HashMap<Ptr, Ptr>,
    /// For each map sort, the functions of a pair of maps that name how many keys a merge adds and which.
    merged: HashMap<Ptr, (Ptr, Ptr)>,
    /// What each term met so far reaches.
    reaches: HashMap<Ptr, Reach>,
    /// The recursive methods, each with whether its body works on texts, which one not yet defined may.
    recursions: HashMap<Ptr, bool>,
    /// While a case is asked again on short lists, the most elements a list has.
    within: Option<u32>,
    /// What holds each list a quantifier counts over to that many elements.
    limits: Vec<Ptr>,
    /// Whether each proof asked for is one.
    lemmas: HashMap<Term, bool>,
    /// Each definition that does not recurse as written, its parameters' names and its body.
    written: HashMap<String, (Vec<String>, Term)>,
}

fn text(pointer: *const c_char) -> String {
    if pointer.is_null() {
        return String::new();
    }
    // SAFETY: Z3 returns a C string it owns until its next call.
    unsafe { CStr::from_ptr(pointer) }.to_string_lossy().into_owned()
}

fn c_string(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

fn count(items: &[Ptr]) -> c_uint {
    items.len() as c_uint
}

impl Builder {
    /// A solver of `context`. With `exact`, the text of an int is its digits, and else a function of the int that nothing
    /// more is known of.
    pub(crate) fn new(context: &Context, exact: bool) -> Builder {
        context.1.set(context.1.get() + 1);
        // SAFETY: each handle comes from the call that makes it, and lives as long as the context.
        unsafe {
            let c = context.0;
            let sorts = [("Bool", Z3_mk_bool_sort(c)), ("Int", Z3_mk_int_sort(c)), ("String", Z3_mk_string_sort(c))]
                .into_iter()
                .map(|(name, sort)| (name.to_owned(), sort))
                .collect();

            Builder {
                mark: context.1.get(),
                seen: 0,
                full: 0,
                fulls: 0,
                c,
                claims: vec![Vec::new()],
                tellings: vec![Vec::new()],
                telling: Vec::new(),
                sorts,
                generics: HashMap::new(),
                instances: HashMap::new(),
                data: HashMap::new(),
                constructors: HashMap::new(),
                reads: HashMap::new(),
                made_by: HashSet::new(),
                globals: HashMap::new(),
                tied: HashMap::new(),
                bound: Vec::new(),
                bindings: 0,
                built: HashMap::new(),
                binders: Vec::new(),
                stated: vec![HashMap::new()],
                builds: HashSet::new(),
                overs: HashMap::new(),
                made_of: HashMap::new(),
                filters: vec![Vec::new()],
                pairs: vec![Vec::new()],
                scopes: vec![Vec::new()],
                open: HashSet::new(),
                pending: Vec::new(),
                lists: HashMap::new(),
                listed: HashMap::new(),
                injections: HashMap::new(),
                exact_text: exact,
                list_of: HashMap::new(),
                junk: HashMap::new(),
                merged: HashMap::new(),
                reaches: HashMap::new(),
                recursions: HashMap::new(),
                within: None,
                limits: Vec::new(),
                lemmas: HashMap::new(),
                written: HashMap::new(),
            }
        }
    }

    fn symbol(&self, name: &str) -> Ptr {
        // SAFETY: Z3 copies the name.
        unsafe { Z3_mk_string_symbol(self.c, c_string(name).as_ptr()) }
    }

    /// The symbol of a datatype or recursive method, which the context keeps by its name past its solver.
    fn kept(&self, name: &str) -> Ptr {
        self.symbol(&format!("{name}~{}", self.mark))
    }

    fn made(&self, term: Ptr, what: &str) -> Result<Ptr, String> {
        if !term.is_null() {
            return Ok(term);
        }
        // SAFETY: the context is live.
        let why = unsafe { text(Z3_get_error_msg(self.c, Z3_get_error_code(self.c))) };

        Err(format!("Z3 refused {what}: {why}"))
    }

    fn sort_of(&self, term: Ptr) -> Ptr {
        // SAFETY: a term of this context.
        unsafe { Z3_get_sort(self.c, term) }
    }

    /// The sort `term` names. `names` holds the sorts a generic datatype's parameters stand for.
    fn sort(&mut self, term: &Term, names: &HashMap<String, Term>) -> Result<Ptr, String> {
        match term {
            Term::Atom(name) => {
                if let Some(of) = names.get(&**name) {
                    return self.sort(of, &HashMap::new());
                }
                self.sorts.get(&**name).copied().ok_or_else(|| format!("no sort {name}"))
            }
            Term::List(items) => {
                let head = items.first().and_then(Term::name).ok_or("a sort with no head")?;
                let arguments: Vec<Term> = items[1..].iter().map(|item| resolved(item, names)).collect();
                if head == "Seq" {
                    let element = self.sort(&arguments[0], &HashMap::new())?;

                    return self.list_sort(element);
                }
                if head == "Array" {
                    let domain = self.sort(&arguments[0], &HashMap::new())?;
                    let range = self.sort(&arguments[1], &HashMap::new())?;
                    // SAFETY: sorts of this context.
                    let sort = unsafe { Z3_mk_array_sort(self.c, domain, range) };

                    return self.made(sort, "an array sort");
                }
                let sorts: Vec<Ptr> =
                    arguments.iter().map(|item| self.sort(item, &HashMap::new())).collect::<Result<_, _>>()?;
                self.instance(head, &arguments, sorts)
            }
        }
    }

    /// The datatype of the generic `head` at `arguments`, declared on its first use.
    fn instance(&mut self, head: &str, arguments: &[Term], sorts: Vec<Ptr>) -> Result<Ptr, String> {
        let key = (head.to_owned(), sorts);
        if let Some(found) = self.instances.get(&key) {
            return Ok(*found);
        }
        let (parameters, body) = self.generics.get(head).cloned().ok_or_else(|| format!("no datatype {head}"))?;
        let parameters: HashMap<String, Term> = parameters.into_iter().zip(arguments.iter().cloned()).collect();
        let written = arguments.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ");
        let name = format!("{head}<{written}>");
        let over_open = key.1.iter().any(|sort| self.open.contains(sort));
        // SAFETY: a forward reference Z3 resolves when the datatype of this name is declared.
        let forward = unsafe { Z3_mk_datatype_sort(self.c, self.kept(&name), 0, std::ptr::null()) };
        self.instances.insert(key, forward);
        let waiting = Pending { name, forward, rows: rows(&body)?, parameters };
        if over_open {
            // It is declared with the datatype it is over, in one group.
            self.open.insert(forward);
            self.walk(&waiting)?;
            self.pending.push(waiting);
            return Ok(forward);
        }
        let outer = std::mem::take(&mut self.pending);
        let open = std::mem::take(&mut self.open);
        let sort = self.declare(waiting);
        self.pending = outer;
        self.open = open;

        sort
    }

    /// Declares each instance a datatype's fields name, before the datatype itself.
    fn walk(&mut self, waiting: &Pending) -> Result<(), String> {
        for (_, fields) in &waiting.rows {
            for (_, of) in fields {
                self.sort(of, &waiting.parameters)?;
            }
        }

        Ok(())
    }

    /// Declares `first` and each datatype waiting with it, and returns the sort of `first`.
    fn declare(&mut self, first: Pending) -> Result<Ptr, String> {
        self.open.insert(first.forward);
        self.walk(&first)?;
        let mut group = vec![first];
        group.append(&mut self.pending);
        // Z3 takes no datatype whose every constructor holds a list of it, though the empty list builds one. Such a one
        // gets a constructor no law names, so a law proves of one value more than the program makes.
        for waiting in &mut group {
            let mut based = false;
            for (_, fields) in &waiting.rows {
                let mut held = false;
                for (_, of) in fields {
                    let sort = self.sort(of, &waiting.parameters)?;
                    held |= self.lists.contains_key(&sort);
                }
                based |= !held;
            }
            if !based && !self.lists.contains_key(&waiting.forward) {
                waiting.rows.push((format!("{}{BASE}", waiting.name), Vec::new()));
            }
        }

        let mut names = Vec::new();
        let mut lists = Vec::new();
        let mut made = Vec::new();
        for waiting in &group {
            names.push(self.kept(&waiting.name));
            let mut constructors = Vec::new();
            // One instance's names apart from another's, so the solver's own printout reads back.
            let own = if waiting.parameters.is_empty() { String::new() } else { format!("!{}", waiting.name) };
            for (constructor, fields) in &waiting.rows {
                let field_names: Vec<Ptr> =
                    fields.iter().map(|(field, _)| self.symbol(&format!("{field}{own}"))).collect();
                let sorts: Vec<Ptr> =
                    fields.iter().map(|(_, of)| self.sort(of, &waiting.parameters)).collect::<Result<_, _>>()?;
                let mut references = vec![0 as c_uint; fields.len()];
                let tester = self.symbol(&format!("is-{constructor}{own}"));
                // SAFETY: the arrays each hold one entry for each field.
                let handle = unsafe {
                    Z3_mk_constructor(
                        self.c,
                        self.symbol(&format!("{constructor}{own}")),
                        tester,
                        count(&field_names),
                        field_names.as_ptr(),
                        sorts.as_ptr(),
                        references.as_mut_ptr(),
                    )
                };
                constructors.push(self.made(handle, "a constructor")?);
            }
            // SAFETY: the constructors of this context.
            lists.push(unsafe { Z3_mk_constructor_list(self.c, count(&constructors), constructors.as_ptr()) });
            made.push(constructors);
        }
        let mut sorts = vec![std::ptr::null_mut(); group.len()];
        // SAFETY: one name, sort and list for each datatype of the group.
        unsafe { Z3_mk_datatypes(self.c, count(&names), names.as_ptr(), sorts.as_mut_ptr(), lists.as_mut_ptr()) };
        let first = self.made(sorts[0], "a datatype")?;

        for ((waiting, constructors), sort) in group.iter().zip(&made).zip(&sorts) {
            let mut data = Data::default();
            for ((constructor, fields), handle) in waiting.rows.iter().zip(constructors) {
                let (mut function, mut tester) = (std::ptr::null_mut(), std::ptr::null_mut());
                let mut accessors = vec![std::ptr::null_mut(); fields.len()];
                // SAFETY: room for one accessor of each field.
                unsafe {
                    Z3_query_constructor(
                        self.c,
                        *handle,
                        fields.len() as c_uint,
                        &raw mut function,
                        &raw mut tester,
                        accessors.as_mut_ptr(),
                    );
                    Z3_del_constructor(self.c, *handle);
                }
                let found = Constructor { function, tester };
                self.made_by.insert(function);
                self.reads.insert(tester, Reads::Is(function));
                for (at, accessor) in accessors.iter().enumerate() {
                    let reads = if constructor == "ok" { Reads::Result(function) } else { Reads::Field(function, at) };
                    self.reads.insert(*accessor, reads);
                }
                data.constructors.insert(constructor.clone(), found);
                self.constructors.insert(constructor.clone(), found);
                for ((field, _), accessor) in fields.iter().zip(&accessors) {
                    data.accessors.insert(field.clone(), *accessor);
                }
                data.fields.insert(constructor.clone(), accessors);
            }
            self.data.insert(*sort, data);
        }
        for list in lists {
            // SAFETY: a list made above.
            unsafe { Z3_del_constructor_list(self.c, list) };
        }
        // Later uses name the declared sorts, not the references that stood for them.
        let declared: HashMap<Ptr, Ptr> =
            group.iter().zip(&sorts).map(|(waiting, sort)| (waiting.forward, *sort)).collect();
        let real = |sort: Ptr| declared.get(&sort).copied().unwrap_or(sort);
        self.instances = std::mem::take(&mut self.instances)
            .into_iter()
            .map(|((head, arguments), sort)| ((head, arguments.into_iter().map(real).collect()), real(sort)))
            .collect();

        for (waiting, sort) in group.iter().zip(&sorts) {
            let Some(element) = self.lists.remove(&waiting.forward) else {
                continue;
            };
            let (Some(made), Some([array, length])) = (
                self.constructor(*sort, &waiting.name),
                self.data.get(sort).and_then(|data| data.fields.get(&waiting.name)).map(Vec::as_slice),
            ) else {
                return Err("a list with no array and length".to_owned());
            };
            let info = ListSort { element: real(element), make: made.function, array: *array, length: *length };
            self.data.remove(sort);
            self.listed.insert(*sort, info);
            self.list_of.remove(&element);
            self.list_of.insert(info.element, *sort);
        }

        Ok(first)
    }

    fn datatype(&mut self, name: &str, body: &Term) -> Result<(), String> {
        if let Some([head, parameters, constructors]) = body.items()
            && head.name() == Some("par")
        {
            let parameters =
                parameters.items().into_iter().flatten().filter_map(|item| item.name().map(str::to_owned)).collect();
            self.generics.insert(name.to_owned(), (parameters, constructors.clone()));
            return Ok(());
        }
        // SAFETY: a forward reference Z3 resolves when the datatype of this name is declared.
        let forward = unsafe { Z3_mk_datatype_sort(self.c, self.kept(name), 0, std::ptr::null()) };
        self.sorts.insert(name.to_owned(), forward);
        let waiting = Pending { name: name.to_owned(), forward, rows: rows(body)?, parameters: HashMap::new() };
        let sort = self.declare(waiting)?;
        self.sorts.insert(name.to_owned(), sort);
        self.open.clear();

        Ok(())
    }

    /// `function` called with `arguments`, each one put into the sort `Unknown` where the function takes that sort, as
    /// a program passes any value where an `object` is taken.
    fn apply(&mut self, function: Ptr, arguments: &[Ptr]) -> Result<Ptr, String> {
        let Some(unknown) = self.sorts.get("Unknown").copied() else {
            return self.app(function, arguments);
        };
        let mut passed = Vec::with_capacity(arguments.len());
        for (place, argument) in arguments.iter().enumerate() {
            // SAFETY: a function of this context and a place of its domain.
            let taken = unsafe {
                if place < Z3_get_domain_size(self.c, function) as usize {
                    Z3_get_domain(self.c, function, place as u32)
                } else {
                    unknown
                }
            };
            let sort = self.sort_of(*argument);
            if taken == unknown && sort != unknown {
                let inject = match self.injections.get(&sort) {
                    Some(inject) => *inject,
                    None => {
                        let name = self.symbol(&format!("inject.{}", sort as usize));
                        // SAFETY: sorts of this context.
                        let inject = unsafe { Z3_mk_func_decl(self.c, name, 1, [sort].as_ptr(), unknown) };
                        self.injections.insert(sort, inject);
                        inject
                    }
                };
                passed.push(self.app(inject, &[*argument])?);
            } else {
                passed.push(*argument);
            }
        }

        self.app(function, &passed)
    }

    fn app(&mut self, function: Ptr, arguments: &[Ptr]) -> Result<Ptr, String> {
        if let (Some(reads), [value]) = (self.reads.get(&function).copied(), arguments)
            && let Some(known) = self.known(reads, *value)
        {
            return Ok(known);
        }
        // SAFETY: a function and terms of this context.
        let term = unsafe { Z3_mk_app(self.c, function, count(arguments), arguments.as_ptr()) };
        self.made(term, "an application")
    }

    /// What `reads` gives of `value`, where the value's own term says which constructor made it. So a call's result is
    /// the value the method returns, and how a list was built is known past the call that returns it.
    fn known(&self, reads: Reads, value: Ptr) -> Option<Ptr> {
        let (head, parts) = self.parts(value)?;
        if let [test, then, otherwise] = parts.as_slice()
            && self.kind(head) == ITE
        {
            let (then, otherwise) = (self.known(reads, *then), self.known(reads, *otherwise));
            return match (then, otherwise, reads) {
                (Some(then), Some(otherwise), _) => Some(self.either(*test, then, otherwise)),
                // The value of a result is read only where it is one.
                (Some(value), None, Reads::Result(_)) | (None, Some(value), Reads::Result(_)) => Some(value),
                _ => None,
            };
        }
        match reads {
            Reads::Field(made, at) => parts.get(at).copied().filter(|_| made == head),
            Reads::Result(made) => parts.first().copied().filter(|_| made == head),
            // SAFETY: the context is live.
            Reads::Is(made) => self
                .made_by
                .contains(&head)
                .then(|| unsafe { if made == head { Z3_mk_true(self.c) } else { Z3_mk_false(self.c) } }),
        }
    }

    /// The function `term` applies and what it is applied to, and none for a number, a bound name or a quantifier.
    fn parts(&self, term: Ptr) -> Option<(Ptr, Vec<Ptr>)> {
        // SAFETY: a term of this context, read as an application only where it is one.
        unsafe {
            if !Z3_is_app(self.c, term) {
                return None;
            }
            let parts = (0..Z3_get_app_num_args(self.c, term)).map(|at| Z3_get_app_arg(self.c, term, at)).collect();

            Some((Z3_get_app_decl(self.c, term), parts))
        }
    }

    fn kind(&self, function: Ptr) -> c_uint {
        // SAFETY: a function of this context.
        unsafe { Z3_get_decl_kind(self.c, function) }
    }

    /// What `term` holds, itself or through a recursive method it calls.
    fn reach(&mut self, term: Ptr) -> Reach {
        if let Some(reach) = self.reaches.get(&term) {
            return *reach;
        }
        // SAFETY: a term of this context, whose body is read only where it is a quantifier.
        let (texts, body) = unsafe {
            let body = (Z3_get_ast_kind(self.c, term) == QUANTIFIER).then(|| Z3_get_quantifier_body(self.c, term));

            (Z3_is_string(self.c, term), body)
        };
        let mut reach = Reach { texts, recursion: false };
        let mut parts: Vec<Ptr> = body.into_iter().collect();
        if let Some((head, arguments)) = self.parts(term) {
            let recursion = self.recursions.get(&head).copied();
            reach.texts |= TEXTS.contains(&self.kind(head)) || recursion == Some(true);
            reach.recursion = recursion.is_some();
            parts.extend(arguments);
        }
        for part in parts {
            let of = self.reach(part);
            reach.texts |= of.texts;
            reach.recursion |= of.recursion;
        }
        self.reaches.insert(term, reach);

        reach
    }

    /// `test ? then : otherwise`, and the one of them it is where the test is known.
    fn either(&self, test: Ptr, then: Ptr, otherwise: Ptr) -> Ptr {
        match self.parts(test).map(|(head, _)| self.kind(head)) {
            Some(TRUE) => then,
            Some(FALSE) => otherwise,
            // SAFETY: a claim and two values of one sort.
            _ => unsafe { Z3_mk_ite(self.c, test, then, otherwise) },
        }
    }

    /// A parameter or bound name's own constant, apart from every other.
    fn fresh(&mut self, name: &str, sort: Ptr) -> Ptr {
        // SAFETY: Z3 copies the prefix.
        unsafe { Z3_mk_fresh_const(self.c, c_string(name).as_ptr(), sort) }
    }

    /// The definition `name` built from its body, put in the place of its written form.
    fn unwritten(&mut self, name: &str) -> Result<Option<Global>, String> {
        let Some(Global::Written(rows, body, _)) = self.globals.get(name).cloned() else {
            return Ok(self.globals.get(name).cloned());
        };
        // The definitions it names are built first, in the order they were written, as building each when it was
        // written would have.
        let mut needed = Vec::new();
        self.pending(&body, &mut needed);
        needed.sort_by_key(|(_, at)| *at);
        needed.dedup();
        for (needed, _) in needed {
            self.unwritten(&needed)?;
        }
        let outer = (std::mem::take(&mut self.bound), std::mem::take(&mut self.binders));
        let parameters = self.bind(&rows);
        let body = parameters.and_then(|parameters| self.term(&body).map(|body| (parameters, body)));
        (self.bound, self.binders) = outer;
        let (parameters, body) = body?;
        let built = Global::Macro(parameters, body);
        self.globals.insert(name.to_owned(), built.clone());
        Ok(Some(built))
    }

    /// Each definition not yet built that `term` names, with the place it was written in.
    fn pending(&self, term: &Term, found: &mut Vec<(String, usize)>) {
        match term {
            Term::Atom(name) => {
                if let Some(Global::Written(_, _, at)) = self.globals.get(&**name) {
                    found.push((name.to_string(), *at));
                }
            }
            Term::List(items) => items.iter().for_each(|item| self.pending(item, found)),
        }
    }

    /// Binds each `(name sort)` of `rows` to its own constant.
    fn bind(&mut self, rows: &Term) -> Result<Vec<Ptr>, String> {
        let mut constants = Vec::new();
        for row in rows.items().into_iter().flatten() {
            let Some([Term::Atom(name), of]) = row.items() else {
                return Err("a binding with no sort".to_owned());
            };
            let sort = self.sort(of, &HashMap::new())?;
            let constant = self.fresh(name, sort);
            self.bind_name(name.to_string(), constant);
            self.binders.push(constant);
            constants.push(constant);
        }

        Ok(constants)
    }

    fn term(&mut self, term: &Term) -> Result<Ptr, String> {
        let items = match term {
            Term::Atom(name) => return self.name(name),
            Term::List(items) => items,
        };
        let key = (term.clone(), self.bound.last().map_or(0, |bound| bound.at));
        if let Some(built) = self.built.get(&key) {
            return Ok(*built);
        }
        let built = self.form(term, items)?;
        self.built.insert(key, built);

        Ok(built)
    }

    /// Binds `name` to `value` until the names bound so far are cut back.
    fn bind_name(&mut self, name: String, value: Ptr) {
        self.bindings += 1;
        self.bound.push(Bound { name, value, at: self.bindings });
    }

    fn terms(&mut self, items: &[Term]) -> Result<Vec<Ptr>, String> {
        items.iter().map(|item| self.term(item)).collect()
    }

    fn name(&mut self, name: &str) -> Result<Ptr, String> {
        if let Some(bound) = self.bound.iter().rev().find(|bound| bound.name == name) {
            return Ok(bound.value);
        }
        if let Some(built) = self.called(name, &[]) {
            return built;
        }
        match self.globals.get(name) {
            Some(Global::Constant(value)) => return Ok(*value),
            Some(Global::Macro(parameters, body)) if parameters.is_empty() => return Ok(*body),
            Some(Global::Written(..)) => {
                if let Some(Global::Macro(parameters, body)) = self.unwritten(name)? {
                    if parameters.is_empty() {
                        return Ok(body);
                    }
                }
            }
            Some(Global::Function(function)) => {
                let function = *function;
                return self.app(function, &[]);
            }
            _ => {}
        }
        if let Some(constructor) = self.constructors.get(name) {
            let function = constructor.function;
            return self.app(function, &[]);
        }
        // SAFETY: the context is live, and Z3 copies each string.
        let value = unsafe {
            match name {
                "true" => Z3_mk_true(self.c),
                "false" => Z3_mk_false(self.c),
                _ if name.starts_with('"') => {
                    let written = name[1..name.len() - 1].replace("\"\"", "\"");
                    Z3_mk_string(self.c, c_string(&written).as_ptr())
                }
                _ if name.bytes().all(|byte| byte.is_ascii_digit()) => {
                    Z3_mk_numeral(self.c, c_string(name).as_ptr(), self.sorts["Int"])
                }
                _ => return Err(format!("no name {name}")),
            }
        };
        self.made(value, "a value")
    }

    fn constructor(&self, sort: Ptr, name: &str) -> Option<Constructor> {
        self.data.get(&sort)?.constructors.get(name).copied()
    }

    fn found(&self, sort: Ptr, name: &str) -> Result<Constructor, String> {
        self.constructor(sort, name).ok_or_else(|| format!("no constructor {name}"))
    }

    fn form(&mut self, whole: &Term, items: &[Term]) -> Result<Ptr, String> {
        let Some(head) = items.first() else {
            return Err("an empty term".to_owned());
        };
        if let Some(head) = head.items() {
            return match head {
                [under, is, constructor] if under.name() == Some("_") && is.name() == Some("is") => {
                    let value = self.term(&items[1])?;
                    let sort = self.sort_of(value);
                    let found = self.found(sort, constructor.name().unwrap_or_default())?;
                    self.app(found.tester, &[value])
                }
                [under, constant, of] if under.name() == Some("as") && constant.name() == Some("const") => {
                    let sort = self.sort(of, &HashMap::new())?;
                    let value = self.term(&items[1])?;
                    // SAFETY: an array sort and a value of this context.
                    let built = unsafe {
                        let domain = Z3_get_array_sort_domain(self.c, sort);
                        Z3_mk_const_array(self.c, domain, value)
                    };
                    self.made(built, "a constant array")
                }
                [under, name, of] if under.name() == Some("as") => {
                    let sort = self.sort(of, &HashMap::new())?;
                    let arguments = self.terms(&items[1..])?;
                    let found = self.found(sort, name.name().unwrap_or_default())?;
                    self.app(found.function, &arguments)
                }
                _ => Err(format!("no head {}", items[0])),
            };
        }
        match head.name().unwrap_or_default() {
            "as" => {
                let sort = self.sort(&items[2], &HashMap::new())?;
                let name = items[1].name().unwrap_or_default();
                if name == "seq.empty" {
                    return self.list_empty(sort);
                }
                match self.constructor(sort, name) {
                    Some(found) => self.app(found.function, &[]),
                    None => self.name(name),
                }
            }
            "let" => {
                let mark = self.bound.len();
                let mut bound = Vec::new();
                for row in items[1].items().into_iter().flatten() {
                    let Some([Term::Atom(name), value]) = row.items() else {
                        return Err("a let with no value".to_owned());
                    };
                    bound.push((name.to_string(), self.term(value)?));
                }
                for (name, value) in bound {
                    self.bind_name(name, value);
                }
                let body = self.term(&items[2]);
                self.bound.truncate(mark);
                body
            }
            quantifier @ ("forall" | "exists") => self.quantified(quantifier == "forall", &items[1], &items[2]),
            "!" => self.term(&items[1]),
            "match" => self.matched(&items[1], &items[2]),
            head => {
                let arguments = self.terms(&items[1..])?;
                self.operation(head, whole, &arguments)
            }
        }
    }

    /// `forall` over the places of lists of `most` elements at most, as the claim at each place.
    fn counted(&mut self, names: &[&str], lists: &[Term], body: &Term, most: u32) -> Result<Ptr, String> {
        let mut instances = Vec::new();
        let digits = c_string(&most.to_string());
        for chosen in 0..most.pow(names.len() as u32) {
            let mark = self.bound.len();
            let mut left = chosen;
            for name in names {
                let place = c_string(&(left % most).to_string());
                left /= most;
                // SAFETY: a number of this context.
                let place = unsafe { Z3_mk_numeral(self.c, place.as_ptr(), self.sorts["Int"]) };
                self.bind_name((*name).to_owned(), place);
            }
            for list in lists {
                let list = self.term(list)?;
                let held = self.list_length(list)?;
                // SAFETY: a length of this context, held to a number.
                let limit = unsafe {
                    let most = Z3_mk_numeral(self.c, digits.as_ptr(), self.sorts["Int"]);
                    Z3_mk_le(self.c, held, most)
                };
                self.limits.push(self.made(limit, "a limit")?);
            }
            instances.push(self.term(body)?);
            self.bound.truncate(mark);
        }
        // SAFETY: claims of this context.
        let all = unsafe { Z3_mk_and(self.c, count(&instances), instances.as_ptr()) };

        self.made(all, "a conjunction")
    }

    fn quantified(&mut self, every: bool, rows: &Term, mut body: &Term) -> Result<Ptr, String> {
        if let Some(most) = self.within
            && every
            && let Some((names, lists)) = places(rows, body)
        {
            let body = match body.items() {
                Some([bang, inner, ..]) if bang.name() == Some("!") => inner,
                _ => body,
            };
            return self.counted(&names, &lists, body, most);
        }
        let mark = (self.bound.len(), self.binders.len());
        let constants = self.bind(rows)?;
        let mut patterns = Vec::new();
        if let Some([bang, inner, rest @ ..]) = body.items()
            && bang.name() == Some("!")
        {
            body = inner;
            for pair in rest.chunks(2) {
                if let [key, value] = pair
                    && key.name() == Some(":pattern")
                {
                    let terms = self.terms(value.items().unwrap_or_default())?;
                    // SAFETY: terms of this context.
                    let pattern = unsafe { Z3_mk_pattern(self.c, count(&terms), terms.as_ptr()) };
                    patterns.push(self.made(pattern, "a pattern")?);
                }
            }
        }
        let body = self.term(body)?;
        self.bound.truncate(mark.0);
        self.binders.truncate(mark.1);
        let make = if every { Z3_mk_forall_const } else { Z3_mk_exists_const };
        let (n, m) = (count(&constants), count(&patterns));
        // SAFETY: constants, patterns and a body of this context.
        let term = unsafe { make(self.c, 0, n, constants.as_ptr(), m, patterns.as_ptr(), body) };

        self.made(term, "a quantifier")
    }

    /// The arm whose pattern the subject matches, as a chain of tests that ends in the last arm.
    fn matched(&mut self, subject: &Term, arms: &Term) -> Result<Ptr, String> {
        let subject = self.term(subject)?;
        let sort = self.sort_of(subject);
        let mut chosen = Vec::new();
        for arm in arms.items().unwrap_or_default() {
            let Some([pattern, body]) = arm.items() else {
                return Err("an arm with no body".to_owned());
            };
            let mark = self.bound.len();
            let test = match pattern {
                Term::Atom(name) => match self.constructor(sort, name) {
                    Some(found) => Some(self.app(found.tester, &[subject])?),
                    None => {
                        self.bind_name(name.to_string(), subject);
                        None
                    }
                },
                Term::List(parts) => {
                    let name = parts.first().and_then(Term::name).unwrap_or_default();
                    let found = self.found(sort, name)?;
                    let accessors = self.data.get(&sort).and_then(|data| data.fields.get(name)).cloned();
                    for (part, accessor) in parts[1..].iter().zip(accessors.unwrap_or_default()) {
                        let value = self.app(accessor, &[subject])?;
                        self.bind_name(part.name().unwrap_or_default().to_owned(), value);
                    }
                    Some(self.app(found.tester, &[subject])?)
                }
            };
            let body = self.term(body);
            self.bound.truncate(mark);
            chosen.push((test, body?));
        }
        let Some((_, mut value)) = chosen.pop() else {
            return Err("a match with no arm".to_owned());
        };
        for (test, then) in chosen.into_iter().rev() {
            value = match test {
                Some(test) => {
                    let chosen = self.either(test, then, value);
                    self.made(chosen, "a match")?
                }
                None => then,
            };
        }

        Ok(value)
    }

    /// The definition `name` called with `arguments`, built again from its body, where each `forall` in it counts over the
    /// lists of this call, or where it builds a list or a map. None for any other, whose body is built once.
    fn called(&mut self, name: &str, arguments: &[Ptr]) -> Option<Result<Ptr, String>> {
        if self.within.is_none() && !self.builds.contains(name) {
            return None;
        }
        let (names, body) = self.written.get(name)?.clone();
        let outer = std::mem::take(&mut self.bound);
        names.into_iter().zip(arguments).for_each(|(name, value)| self.bind_name(name, *value));
        let built = self.term(&body);
        self.bound = outer;

        Some(built)
    }

    fn operation(&mut self, head: &str, whole: &Term, arguments: &[Ptr]) -> Result<Ptr, String> {
        if let Some(built) = self.called(head, arguments) {
            return built;
        }
        if let Some(over) = self.overs.get(head).cloned() {
            return self.over(&over, whole, arguments);
        }
        if let Some(found) = self.globals.get(head).cloned() {
            let found = match found {
                Global::Written(..) => self.unwritten(head)?.ok_or("a definition that is not there")?,
                found => found,
            };
            return match found {
                Global::Written(..) => Err(format!("{head} is not built")),
                Global::Function(function) => self.apply(function, arguments),
                Global::Macro(parameters, body) => {
                    let n = count(&parameters);
                    // SAFETY: one argument of the parameter's sort for each parameter.
                    let term = unsafe { Z3_substitute(self.c, body, n, parameters.as_ptr(), arguments.as_ptr()) };
                    self.made(term, "a call")
                }
                Global::Constant(_) => Err(format!("{head} takes no argument")),
            };
        }
        if let Some(first) = arguments.first().copied() {
            // A constructor or an accessor of the datatype of its argument, or of a generic one over it.
            let sort = self.sort_of(first);
            match head {
                "ok" | "some" => {
                    let generic = if head == "ok" { "Res" } else { "Option" };
                    let of = self.named(sort)?;
                    let instance = self.instance(generic, &[of], vec![sort])?;
                    let found = self.found(instance, head)?;
                    return self.app(found.function, arguments);
                }
                "Map.mk" => {
                    let keys = self.element(sort)?;
                    // SAFETY: an array sort of this context.
                    let range = unsafe { Z3_get_array_sort_range(self.c, self.sort_of(arguments[1])) };
                    let values = self.option_value(range)?;
                    let of = [self.named(keys)?, self.named(values)?];
                    let instance = self.instance("Map", &of, vec![keys, values])?;
                    let found = self.found(instance, head)?;
                    return self.app(found.function, arguments);
                }
                "Map.values" => return self.map_values(first),
                "Map.merge" if arguments.len() == 2 => return self.map_merge(first, arguments[1]),
                _ => {}
            }
            if let Some(accessor) = self.data.get(&sort).and_then(|data| data.accessors.get(head)).copied() {
                return self.app(accessor, arguments);
            }
        }
        if let Some(constructor) = self.constructors.get(head) {
            let function = constructor.function;
            return self.app(function, arguments);
        }
        if let Some(built) = self.list_operation(head, whole, arguments) {
            return built;
        }
        let c = self.c;
        let n = count(arguments);
        let array = arguments.as_ptr();
        let at = |index: usize| arguments.get(index).copied().ok_or_else(|| format!("too few arguments in {whole}"));
        // SAFETY: terms of this context, as many as each call takes.
        let term = unsafe {
            match head {
                "and" => Z3_mk_and(c, n, array),
                "or" => Z3_mk_or(c, n, array),
                "not" => Z3_mk_not(c, at(0)?),
                "=>" => Z3_mk_implies(c, at(0)?, at(1)?),
                "=" if arguments.len() == 2 => Z3_mk_eq(c, at(0)?, at(1)?),
                "distinct" => Z3_mk_distinct(c, n, array),
                "ite" => self.either(at(0)?, at(1)?, at(2)?),
                "+" => Z3_mk_add(c, n, array),
                "-" if arguments.len() == 1 => Z3_mk_unary_minus(c, at(0)?),
                "-" => Z3_mk_sub(c, n, array),
                "*" => Z3_mk_mul(c, n, array),
                "div" => Z3_mk_div(c, at(0)?, at(1)?),
                "mod" => Z3_mk_mod(c, at(0)?, at(1)?),
                "<" => Z3_mk_lt(c, at(0)?, at(1)?),
                "<=" => Z3_mk_le(c, at(0)?, at(1)?),
                ">" => Z3_mk_gt(c, at(0)?, at(1)?),
                ">=" => Z3_mk_ge(c, at(0)?, at(1)?),
                "str.from_int" => Z3_mk_int_to_str(c, at(0)?),
                "str.to_int" => Z3_mk_str_to_int(c, at(0)?),
                "str.++" | "seq.++" => Z3_mk_seq_concat(c, n, array),
                "str.len" | "seq.len" => Z3_mk_seq_length(c, at(0)?),
                "seq.nth" => Z3_mk_seq_nth(c, at(0)?, at(1)?),
                "str.at" | "seq.at" => Z3_mk_seq_at(c, at(0)?, at(1)?),
                "seq.unit" => Z3_mk_seq_unit(c, at(0)?),
                "str.contains" | "seq.contains" => Z3_mk_seq_contains(c, at(0)?, at(1)?),
                "str.indexof" | "seq.indexof" => Z3_mk_seq_index(c, at(0)?, at(1)?, at(2)?),
                "str.prefixof" | "seq.prefixof" => Z3_mk_seq_prefix(c, at(0)?, at(1)?),
                "str.suffixof" | "seq.suffixof" => Z3_mk_seq_suffix(c, at(0)?, at(1)?),
                "str.substr" | "seq.extract" => Z3_mk_seq_extract(c, at(0)?, at(1)?, at(2)?),
                "seq.update" => {
                    // The sequence with the one element at the place in the place of the one there, where it has one.
                    let (list, place, unit) = (at(0)?, at(1)?, at(2)?);
                    let int = self.sorts["Int"];
                    let one = Z3_mk_numeral(c, c"1".as_ptr(), int);
                    let zero = Z3_mk_numeral(c, c"0".as_ptr(), int);
                    let length = Z3_mk_seq_length(c, list);
                    let after = [place, one];
                    let after = Z3_mk_add(c, 2, after.as_ptr());
                    let rest = [length, after];
                    let rest = Z3_mk_sub(c, 2, rest.as_ptr());
                    let parts =
                        [Z3_mk_seq_extract(c, list, zero, place), unit, Z3_mk_seq_extract(c, list, after, rest)];
                    let replaced = Z3_mk_seq_concat(c, 3, parts.as_ptr());
                    let inside = [Z3_mk_le(c, zero, place), Z3_mk_lt(c, place, length)];
                    Z3_mk_ite(c, Z3_mk_and(c, 2, inside.as_ptr()), replaced, list)
                }
                _ => return Err(format!("no operation {head}")),
            }
        };

        self.made(term, head)
    }

    /// The value sort an `Option` sort holds.
    fn option_value(&self, option: Ptr) -> Result<Ptr, String> {
        self.instances
            .iter()
            .find(|((head, _), found)| head == "Option" && **found == option)
            .map(|((_, sorts), _)| sorts[0])
            .ok_or_else(|| "an option was expected".to_owned())
    }

    /// The sort of the lists of `element`: an array from a place to an element, and a length.
    fn list_sort(&mut self, element: Ptr) -> Result<Ptr, String> {
        if let Some(sort) = self.list_of.get(&element) {
            return Ok(*sort);
        }
        let of = self.named(element)?;
        let name = of.to_string();
        if self.open.contains(&element) {
            // A type that holds a list of itself: the list is declared with it, in one group.
            let name = format!("List<{name}>");
            // SAFETY: a forward reference Z3 resolves when the datatype of this name is declared.
            let forward = unsafe { Z3_mk_datatype_sort(self.c, self.kept(&name), 0, std::ptr::null()) };
            self.open.insert(forward);
            self.lists.insert(forward, element);
            self.list_of.insert(element, forward);
            let items = Term::list(vec![Term::atom("Array"), Term::atom("Int"), of]);
            let fields = vec![("list.arr".to_owned(), items), ("list.len".to_owned(), Term::atom("Int"))];
            let rows = vec![(name.clone(), fields)];
            self.pending.push(Pending { name, forward, rows, parameters: HashMap::new() });
            return Ok(forward);
        }
        let int = self.sorts["Int"];
        let names = [self.symbol("list.arr"), self.symbol("list.len")];
        let symbol = self.kept(&format!("List<{name}>"));
        // SAFETY: sorts of this context, with room for the one constructor and its two accessors.
        let (sort, make, accessors) = unsafe {
            let sorts = [Z3_mk_array_sort(self.c, int, element), int];
            let mut make = std::ptr::null_mut();
            let mut accessors = [std::ptr::null_mut(); 2];
            let sort = Z3_mk_tuple_sort(
                self.c,
                symbol,
                2,
                names.as_ptr(),
                sorts.as_ptr(),
                &raw mut make,
                accessors.as_mut_ptr(),
            );
            (sort, make, accessors)
        };
        let sort = self.made(sort, "a list sort")?;
        self.made_by.insert(make);
        self.reads.extend(accessors.iter().enumerate().map(|(at, accessor)| (*accessor, Reads::Field(make, at))));
        self.listed.insert(sort, ListSort { element, make, array: accessors[0], length: accessors[1] });
        self.list_of.insert(element, sort);

        Ok(sort)
    }

    fn list_info(&self, term: Ptr) -> Result<ListSort, String> {
        self.listed.get(&self.sort_of(term)).copied().ok_or_else(|| "a list was expected".to_owned())
    }

    fn list_array(&mut self, list: Ptr) -> Result<Ptr, String> {
        let info = self.list_info(list)?;
        self.app(info.array, &[list])
    }

    /// The length of `list`, never below 0.
    fn list_length(&mut self, list: Ptr) -> Result<Ptr, String> {
        let info = self.list_info(list)?;
        let raw = self.app(info.length, &[list])?;
        let zero = self.numeral(0);
        // SAFETY: terms of this context.
        let held = unsafe { Z3_mk_ite(self.c, Z3_mk_ge(self.c, raw, zero), raw, zero) };
        self.made(held, "a length")
    }

    fn list_make(&mut self, sort: Ptr, array: Ptr, length: Ptr) -> Result<Ptr, String> {
        let make = self.listed.get(&sort).map(|info| info.make).ok_or("a list sort was expected")?;
        self.app(make, &[array, length])
    }

    /// The one value, of which nothing is known, that a list of `element` holds at each place outside it. So lists of the
    /// same items are one value, and a method gives the same for both.
    fn junk(&mut self, element: Ptr) -> Ptr {
        if let Some(junk) = self.junk.get(&element) {
            return *junk;
        }
        let junk = self.fresh("list.junk", element);
        self.junk.insert(element, junk);

        junk
    }

    /// The array that holds [`Builder::junk`] at every place.
    fn junk_array(&mut self, element: Ptr) -> Ptr {
        let junk = self.junk(element);
        let int = self.sorts["Int"];
        // SAFETY: a sort and a value of this context.
        unsafe { Z3_mk_const_array(self.c, int, junk) }
    }

    fn list_empty(&mut self, sort: Ptr) -> Result<Ptr, String> {
        let element = self.listed.get(&sort).map(|info| info.element).ok_or("a list sort was expected")?;
        let array = self.junk_array(element);
        let zero = self.numeral(0);
        self.list_make(sort, array, zero)
    }

    fn list_unit(&mut self, item: Ptr) -> Result<Ptr, String> {
        let element = self.sort_of(item);
        let sort = self.list_sort(element)?;
        let junk = self.junk_array(element);
        let (zero, one) = (self.numeral(0), self.numeral(1));
        // SAFETY: an array, a place and an element of this context.
        let array = unsafe { Z3_mk_store(self.c, junk, zero, item) };
        self.made(array, "a list of one item")?;
        let list = self.list_make(sort, array, one)?;
        self.made_of.insert(list, Made::Unit(item));

        Ok(list)
    }

    /// `list` with `item` after its last: a write at the place after the last.
    fn list_push(&mut self, list: Ptr, item: Ptr) -> Result<Ptr, String> {
        let (array, length) = (self.list_array(list)?, self.list_length(list)?);
        let one = self.numeral(1);
        // SAFETY: arrays and places of this context.
        let written = unsafe { Z3_mk_store(self.c, array, length, item) };
        self.made(written, "a list with one more item")?;
        // SAFETY: two places of this context.
        let total = unsafe { Z3_mk_add(self.c, 2, [length, one].as_ptr()) };
        let sort = self.sort_of(list);
        self.list_make(sort, written, total)
    }

    /// The array `name` of `arguments`, which holds `value` at each `place`: a function of them, so two lists built alike
    /// are one, and a name for it, of which a statement says what it holds. As a lambda, each instance the solver makes of
    /// it is work its steps don't count, so a question ran long after its steps were to end it.
    ///
    /// Each of `from` is an array the value reads, with how many places on it reads it: where the solver meets an item of
    /// that array, it is told what this one holds of it.
    fn array_of(
        &mut self,
        name: &str,
        arguments: &[Ptr],
        place: Ptr,
        value: Ptr,
        from: &[(Ptr, Option<Ptr>)],
    ) -> Result<Ptr, String> {
        let domain: Vec<Ptr> = arguments.iter().map(|argument| self.sort_of(*argument)).collect();
        // SAFETY: sorts of this context.
        let function = unsafe {
            let sort = Z3_mk_array_sort(self.c, self.sort_of(place), self.sort_of(value));
            Z3_mk_func_decl(self.c, self.symbol(name), count(&domain), domain.as_ptr(), sort)
        };
        let made = self.app(function, arguments)?;
        if let Some(array) = self.stated.iter().find_map(|stated| stated.get(&made)) {
            return Ok(*array);
        }

        let names = self.around(made);
        let array = self.name_of(name, &names, made)?;
        let outer = std::mem::replace(&mut self.telling, told_with(&names, &[array]));
        self.state(&names, array, self.equal(array, made))?;
        let places = [names.as_slice(), &[place]].concat();
        // SAFETY: an array of this context and a place in it.
        let read = unsafe { Z3_mk_select(self.c, array, place) };
        let holds = self.equal(read, value);
        self.state(&places, read, holds)?;
        for (source, on) in from {
            let source = self.called_so(&format!("{name}.of"), &names, *source)?;
            // SAFETY: terms of this context, and a place put in the place of another.
            let (item, holds) = unsafe {
                let held = on.map_or(place, |on| Z3_mk_add(self.c, 2, [place, on].as_ptr()));
                let holds = Z3_substitute(self.c, holds, 1, [place].as_ptr(), [held].as_ptr());
                (Z3_mk_select(self.c, source, place), holds)
            };
            self.state(&places, item, holds)?;
        }
        self.telling = outer;
        if let Some(stated) = self.stated.last_mut() {
            stated.insert(made, array);
        }

        Ok(array)
    }

    /// The names bound around the term now built that `term` is of.
    fn around(&mut self, term: Ptr) -> Vec<Ptr> {
        let mut names = self.binders.clone();
        names.retain(|name| self.holds(term, *name));

        names
    }

    /// A name of its own for `term`, which is of `names`, since a pattern takes no term with a condition in it, as a
    /// length has.
    fn called_so(&mut self, name: &str, names: &[Ptr], term: Ptr) -> Result<Ptr, String> {
        let named = self.name_of(name, names, term)?;
        self.state(names, named, self.equal(named, term))?;

        Ok(named)
    }

    /// A new name for `term`, which is of `names`, of which nothing is stated yet.
    fn name_of(&mut self, name: &str, names: &[Ptr], term: Ptr) -> Result<Ptr, String> {
        let domain: Vec<Ptr> = names.iter().map(|name| self.sort_of(*name)).collect();
        let sort = self.sort_of(term);
        // A fresh name of Z3's is one it never looks for when it picks where to use a `forall`, and this is the one to
        // look for.
        self.bindings += 1;
        let symbol = self.kept(&format!("{name}!{}", self.bindings));
        // SAFETY: sorts of this context.
        let function = unsafe { Z3_mk_func_decl(self.c, symbol, count(&domain), domain.as_ptr(), sort) };

        self.app(function, names)
    }

    /// States `claim` for every value of `names`, where the solver meets `read`.
    fn state(&mut self, names: &[Ptr], read: Ptr, claim: Ptr) -> Result<(), String> {
        let claim = if names.is_empty() {
            claim
        } else {
            // SAFETY: terms of this context, and constants of it to bind.
            unsafe {
                let reads = [Z3_mk_pattern(self.c, 1, [read].as_ptr())];
                Z3_mk_forall_const(self.c, 1, count(names), names.as_ptr(), 1, reads.as_ptr(), claim)
            }
        };
        let claim = self.made(claim, "what an array holds")?;
        match self.tellings.last_mut() {
            Some(tellings) if !self.telling.is_empty() => tellings.push((self.telling.clone(), claim)),
            _ => self.assert(claim),
        }

        Ok(())
    }

    /// Whether `term` holds the constant `name`.
    fn holds(&mut self, term: Ptr, name: Ptr) -> bool {
        let sort = self.sort_of(name);
        let other = self.fresh("other", sort);
        // SAFETY: terms of this context, and a constant of it put in the place of another of its sort.
        unsafe { Z3_substitute(self.c, term, 1, [name].as_ptr(), [other].as_ptr()) != term }
    }

    fn list_join(&mut self, first: Ptr, second: Ptr) -> Result<Ptr, String> {
        let (before, after) = (self.list_array(first)?, self.list_array(second)?);
        let (left, right) = (self.list_length(first)?, self.list_length(second)?);
        let int = self.sorts["Int"];
        let place = self.fresh("list.at", int);
        // SAFETY: terms of this context.
        let (held, total) = unsafe {
            let c = self.c;
            let inside = Z3_mk_lt(c, place, left);
            let moved = [place, left];
            let shifted = Z3_mk_sub(c, 2, moved.as_ptr());
            let body = Z3_mk_ite(c, inside, Z3_mk_select(c, before, place), Z3_mk_select(c, after, shifted));
            let sizes = [left, right];

            (body, Z3_mk_add(c, 2, sizes.as_ptr()))
        };
        let held = self.kept_inside(place, total, held);
        let array = self.array_of(
            "list.join",
            &[before, left, after, total],
            place,
            held,
            &[(before, None), (after, Some(left))],
        )?;
        let sort = self.sort_of(first);
        let joined = self.list_make(sort, array, total)?;
        let zero = self.numeral(0);
        // SAFETY: terms of this context.
        let held = unsafe {
            let (no_first, no_second) = (Z3_mk_eq(self.c, left, zero), Z3_mk_eq(self.c, right, zero));
            Z3_mk_ite(self.c, no_first, second, Z3_mk_ite(self.c, no_second, first, joined))
        };

        let held = self.made(held, "a join")?;
        self.made_of.insert(held, Made::Join(first, second));

        Ok(held)
    }

    /// `value`, the item at `place` of a list of `length` items, and [`Builder::junk`] where `place` is outside it.
    fn kept_inside(&mut self, place: Ptr, length: Ptr, value: Ptr) -> Ptr {
        let inside = self.in_range(place, length);
        let sort = self.sort_of(value);
        let junk = self.junk(sort);
        // SAFETY: terms of this context.
        unsafe { Z3_mk_ite(self.c, inside, value, junk) }
    }

    /// Whether `place` is a place of a list of `length` elements.
    fn in_range(&self, place: Ptr, length: Ptr) -> Ptr {
        let zero = self.numeral(0);
        // SAFETY: terms of this context.
        unsafe {
            let both = [Z3_mk_le(self.c, zero, place), Z3_mk_lt(self.c, place, length)];
            Z3_mk_and(self.c, 2, both.as_ptr())
        }
    }

    fn list_equal(&mut self, left: Ptr, right: Ptr) -> Result<Ptr, String> {
        let (first, second) = (self.list_array(left)?, self.list_array(right)?);
        let (long, longer) = (self.list_length(left)?, self.list_length(right)?);
        if let Some(most) = self.within {
            // SAFETY: lengths and places of this context.
            let mut parts = unsafe {
                self.limits.push(Z3_mk_le(self.c, long, self.numeral(i64::from(most))));
                vec![Z3_mk_eq(self.c, long, longer)]
            };
            for place in 0..i64::from(most) {
                let place = self.numeral(place);
                let inside = self.in_range(place, long);
                // SAFETY: arrays of this context and a place in each.
                parts.push(unsafe {
                    let same =
                        Z3_mk_eq(self.c, Z3_mk_select(self.c, first, place), Z3_mk_select(self.c, second, place));
                    Z3_mk_implies(self.c, inside, same)
                });
            }
            // SAFETY: claims of this context.
            return self.made(unsafe { Z3_mk_and(self.c, count(&parts), parts.as_ptr()) }, "an equality of lists");
        }
        let int = self.sorts["Int"];
        let place = self.fresh("list.at", int);
        let inside = self.in_range(place, long);
        // SAFETY: terms of this context.
        let built = unsafe {
            let c = self.c;
            let same = Z3_mk_eq(c, Z3_mk_select(c, first, place), Z3_mk_select(c, second, place));
            let each =
                Z3_mk_forall_const(c, 0, 1, [place].as_ptr(), 0, std::ptr::null(), Z3_mk_implies(c, inside, same));
            let parts = [Z3_mk_eq(c, long, longer), each];
            Z3_mk_and(c, 2, parts.as_ptr())
        };
        let built = self.made(built, "an equality of lists")?;
        if self.binders.is_empty() {
            // SAFETY: claims of this context.
            let one = unsafe { Z3_mk_implies(self.c, built, Z3_mk_eq(self.c, left, right)) };
            self.assert(one);
        }

        Ok(built)
    }

    /// States what each value a program makes keeps and its datatype alone does not, of the unknown `value` and what it
    /// holds, but not of a value of one of the types `inside_of`, which it is inside of: a map holds a value for each of its keys and for no other, and has each key once, and
    /// no value is the base case [`Builder::declare`] adds. `names` are the places `value` is read at, where `read` is,
    /// and `known` holds of them.
    fn state_kept(
        &mut self,
        value: Ptr,
        names: &[Ptr],
        read: Ptr,
        known: &[Ptr],
        inside_of: &[Ptr],
    ) -> Result<(), String> {
        let sort = self.sort_of(value);
        let holds = |builder: &Self, known: &[Ptr], claim: Ptr| {
            // SAFETY: claims of this context.
            unsafe { Z3_mk_implies(builder.c, Z3_mk_and(builder.c, count(known), known.as_ptr()), claim) }
        };
        if self.listed.contains_key(&sort) {
            let (array, length, int) = (self.list_array(value)?, self.list_length(value)?, self.sorts["Int"]);
            // A list held to a few items says it of each, which leaves the solver no `forall` to find values for.
            let places: Vec<Ptr> = match self.within {
                Some(most) => (0..i64::from(most)).map(|place| self.numeral(place)).collect(),
                None => vec![self.fresh("list.at", int)],
            };
            for place in places {
                // SAFETY: an array of this context and a place in it.
                let item = unsafe { Z3_mk_select(self.c, array, place) };
                let item = self.made(item, "an item")?;
                let known = [known, &[self.in_range(place, length)]].concat();
                if self.within.is_some() {
                    self.state_kept(item, names, read, &known, inside_of)?;
                } else {
                    self.state_kept(item, &[names, &[place]].concat(), item, &known, inside_of)?;
                }
            }

            return Ok(());
        }
        let Some(data) = self.data.get(&sort) else {
            return Ok(());
        };
        if let (Some(keys), Some(at)) = (data.accessors.get("Map.keys").copied(), data.accessors.get("Map.at").copied())
        {
            let (keys, at) = (self.app(keys, &[value])?, self.app(at, &[value])?);
            let (array, length) = (self.list_array(keys)?, self.list_length(keys)?);
            let (element, int) = (self.element(self.sort_of(keys))?, self.sorts["Int"]);
            let domain: Vec<Ptr> = names.iter().map(|name| self.sort_of(*name)).chain([element]).collect();
            // SAFETY: an array and sorts of this context.
            let (values, place_of) = unsafe {
                let name = c"map.place".as_ptr();
                let place_of = Z3_mk_fresh_func_decl(self.c, name, count(&domain), domain.as_ptr(), int);
                (Z3_get_array_sort_range(self.c, self.sort_of(at)), place_of)
            };
            let some = self.constructor(values, "some").ok_or("an option with no value")?.tester;
            // SAFETY: an array of this context and a value of its domain.
            let select = |builder: &Self, array: Ptr, of: Ptr| unsafe { Z3_mk_select(builder.c, array, of) };

            let key = self.fresh("map.key", element);
            let keyed = [names, &[key]].concat();
            let (held, found) = (select(self, at, key), self.app(place_of, &keyed)?);
            let inside = self.in_range(found, length);
            // SAFETY: claims of this context.
            let listed = unsafe {
                let parts = [inside, Z3_mk_eq(self.c, select(self, array, found), key)];
                Z3_mk_and(self.c, 2, parts.as_ptr())
            };
            let is_held = self.app(some, &[held])?;
            // The key at the place of any key is at that place, where every key the map lacks has one place. So the solver
            // ends at a key's place, before it knows whether the map has the key.
            let back = self.app(place_of, &[names, &[select(self, array, found)]].concat())?;
            let listed = holds(self, &[known, &[is_held]].concat(), listed);
            // SAFETY: claims of this context.
            let told = unsafe { Z3_mk_and(self.c, 2, [Z3_mk_eq(self.c, back, found), listed].as_ptr()) };
            self.state(&keyed, held, told)?;

            // How many keys a map has follows from what it holds, so two maps that hold the same have as many.
            let size = self.symbol("map.size");
            // SAFETY: an array of this context, its sort, and a name of it.
            let size = unsafe { Z3_mk_func_decl(self.c, size, 1, [self.sort_of(at)].as_ptr(), int) };
            let size = self.app(size, &[at])?;
            // SAFETY: two numbers of this context.
            let sized = unsafe { Z3_mk_eq(self.c, length, size) };
            self.state(names, at, holds(self, known, sized))?;

            let place = self.fresh("map.at", int);
            let item = select(self, array, place);
            let is_held = self.app(some, &[select(self, at, item)])?;
            let found = self.app(place_of, &[names, &[item]].concat())?;
            let inside = self.in_range(place, length);
            // SAFETY: claims of this context.
            let once = unsafe { Z3_mk_and(self.c, 2, [is_held, Z3_mk_eq(self.c, found, place)].as_ptr()) };

            return self.state(&[names, &[place]].concat(), item, holds(self, &[known, &[inside]].concat(), once));
        }

        let mut constructors: Vec<(String, Ptr, Vec<Ptr>)> = (data.constructors.iter())
            .map(|(name, made)| (name.clone(), made.tester, data.fields.get(name).cloned().unwrap_or_default()))
            .collect();
        constructors.sort();
        for (name, tester, fields) in constructors {
            let is = self.app(tester, &[value])?;
            if name.ends_with(BASE) {
                // SAFETY: a claim of this context.
                let not = unsafe { Z3_mk_not(self.c, is) };
                self.state(names, read, holds(self, known, not))?;
            }
            for field in fields.into_iter().filter(|_| !inside_of.contains(&sort)) {
                let held = self.app(field, &[value])?;
                self.state_kept(held, names, read, &[known, &[is]].concat(), &[inside_of, &[sort]].concat())?;
            }
        }

        Ok(())
    }

    /// The map `first` with each entry of `second` written over it, as a prelude states a merge: a key is there when
    /// either map has it, and its value is the right map's where that has it. The key list is the left map's, then
    /// as many keys as the pair has new ones, which are never more than the right map's.
    fn map_merge(&mut self, first: Ptr, second: Ptr) -> Result<Ptr, String> {
        let sort = self.sort_of(first);
        let data = self.data.get(&sort).ok_or("a map was expected")?;
        let keys_of = data.accessors.get("Map.keys").copied().ok_or("a map with no keys")?;
        let at_of = data.accessors.get("Map.at").copied().ok_or("a map with no array")?;
        let make = data.constructors.get("Map.mk").map(|found| found.function).ok_or("a map with no constructor")?;
        let (keys_a, at_a) = (self.app(keys_of, &[first])?, self.app(at_of, &[first])?);
        let (keys_b, at_b) = (self.app(keys_of, &[second])?, self.app(at_of, &[second])?);
        let at_sort = self.sort_of(at_a);
        // SAFETY: an array sort of this context.
        let (key_sort, option) =
            unsafe { (Z3_get_array_sort_domain(self.c, at_sort), Z3_get_array_sort_range(self.c, at_sort)) };
        let tester = self
            .data
            .get(&option)
            .and_then(|data| data.constructors.get("some"))
            .map(|found| found.tester)
            .ok_or("an option with no some")?;
        let key = self.fresh("map.key", key_sort);
        // SAFETY: arrays and a key of this context.
        let (right, left) = unsafe { (Z3_mk_select(self.c, at_b, key), Z3_mk_select(self.c, at_a, key)) };
        let has = self.app(tester, &[right])?;
        // SAFETY: terms of this context.
        let held = unsafe { Z3_mk_ite(self.c, has, right, left) };
        let at = self.array_of("map.join", &[at_a, at_b], key, held, &[])?;
        let int = self.sorts["Int"];
        let (new, extra) = match self.merged.get(&sort) {
            Some(found) => *found,
            None => {
                let pair = [sort, sort];
                // SAFETY: sorts of this context.
                let found = unsafe {
                    let extra_sort = Z3_mk_array_sort(self.c, int, key_sort);
                    (
                        Z3_mk_func_decl(self.c, self.symbol("map.merge.new"), 2, pair.as_ptr(), int),
                        Z3_mk_func_decl(self.c, self.symbol("map.merge.keys"), 2, pair.as_ptr(), extra_sort),
                    )
                };
                self.merged.insert(sort, found);
                found
            }
        };
        let (new, extra) = (self.app(new, &[first, second])?, self.app(extra, &[first, second])?);
        let (before, length_a, length_b) =
            (self.list_array(keys_a)?, self.list_length(keys_a)?, self.list_length(keys_b)?);
        let zero = self.numeral(0);
        let place = self.fresh("map.place", int);
        // SAFETY: terms of this context.
        let (held, total) = unsafe {
            let c = self.c;
            // At least the right map's keys that the left map cannot hold, and at most all of the right map's.
            let spare = [length_b, length_a];
            let short = Z3_mk_sub(c, 2, spare.as_ptr());
            let low = Z3_mk_ite(c, Z3_mk_gt(c, short, zero), short, zero);
            let below = Z3_mk_lt(c, new, low);
            let above = Z3_mk_gt(c, new, length_b);
            let clamped = Z3_mk_ite(c, below, low, Z3_mk_ite(c, above, length_b, new));
            let moved = [place, length_a];
            let shifted = Z3_mk_sub(c, 2, moved.as_ptr());
            let inside = Z3_mk_lt(c, place, length_a);
            let body = Z3_mk_ite(c, inside, Z3_mk_select(c, before, place), Z3_mk_select(c, extra, shifted));
            let sizes = [length_a, clamped];

            (body, Z3_mk_add(c, 2, sizes.as_ptr()))
        };
        let held = self.kept_inside(place, total, held);
        let array = self.array_of("map.join.keys", &[before, length_a, extra, total], place, held, &[])?;
        let keys = self.list_make(self.sort_of(keys_a), array, total)?;

        self.app(make, &[keys, at])
    }

    /// The values of a map, each the value of the key at its place among the keys.
    fn map_values(&mut self, map: Ptr) -> Result<Ptr, String> {
        let sort = self.sort_of(map);
        let data = self.data.get(&sort).ok_or("a map was expected")?;
        let (keys, at) = (data.accessors.get("Map.keys").copied(), data.accessors.get("Map.at").copied());
        let (Some(keys), Some(at)) = (keys, at) else {
            return Err("a map with no keys".to_owned());
        };
        let (keys, at) = (self.app(keys, &[map])?, self.app(at, &[map])?);
        let (key_array, length) = (self.list_array(keys)?, self.list_length(keys)?);
        // SAFETY: an array sort of this context.
        let range = unsafe { Z3_get_array_sort_range(self.c, self.sort_of(at)) };
        let held = self.data.get(&range).and_then(|data| data.accessors.get("val")).copied();
        let held = held.ok_or("an option with no value")?;
        let int = self.sorts["Int"];
        let place = self.fresh("map.at", int);
        // SAFETY: arrays and a place of this context.
        let entry = unsafe { Z3_mk_select(self.c, at, Z3_mk_select(self.c, key_array, place)) };
        let value = self.app(held, &[entry])?;
        let element = self.sort_of(value);
        let value = self.kept_inside(place, length, value);
        let array = self.array_of("map.values", &[key_array, at, length], place, value, &[(key_array, None)])?;
        let sort = self.list_sort(element)?;
        self.list_make(sort, array, length)
    }

    /// The operations on lists, arrays and products, as `head` names one of them, and none for any other.
    fn list_operation(&mut self, head: &str, whole: &Term, arguments: &[Ptr]) -> Option<Result<Ptr, String>> {
        let lists = arguments.first().is_some_and(|first| self.listed.contains_key(&self.sort_of(*first)));
        Some(match head {
            "select" if arguments.len() == 2 => {
                // SAFETY: an array and a place of this context.
                let built = unsafe { Z3_mk_select(self.c, arguments[0], arguments[1]) };
                self.made(built, "a read")
            }
            "store" if arguments.len() == 3 => {
                // SAFETY: an array, a place and a value of this context.
                let built = unsafe { Z3_mk_store(self.c, arguments[0], arguments[1], arguments[2]) };
                self.made(built, "a write")
            }
            // That two lists are one value, which a fact says of lists of the same items.
            "list.same" if arguments.len() == 2 => {
                // SAFETY: lists of this context.
                let same = unsafe { Z3_mk_eq(self.c, arguments[0], arguments[1]) };
                self.made(same, "a list that is another")
            }
            "=" if lists && arguments.len() == 2 => self.list_equal(arguments[0], arguments[1]),
            "distinct" if lists && arguments.len() == 2 => self.list_equal(arguments[0], arguments[1]).map(|equal| {
                // SAFETY: a claim of this context.
                unsafe { Z3_mk_not(self.c, equal) }
            }),
            "seq.len" if arguments.len() == 1 => self.list_length(arguments[0]),
            "seq.nth" if arguments.len() == 2 => self.list_array(arguments[0]).and_then(|array| {
                // SAFETY: an array and a place of this context.
                let built = unsafe { Z3_mk_select(self.c, array, arguments[1]) };
                self.made(built, "an item")
            }),
            "seq.unit" if arguments.len() == 1 => self.list_unit(arguments[0]),
            "seq.++" if !arguments.is_empty() => {
                let parts = whole.items().unwrap_or_default();
                let mut joined = Ok(arguments[0]);
                for (at, next) in arguments[1..].iter().enumerate() {
                    let single = parts.get(at + 2).is_some_and(|part| part.head() == Some("seq.unit"));
                    joined = joined.and_then(|held| {
                        if !single {
                            return self.list_join(held, *next);
                        }
                        let items = self.list_array(*next)?;
                        let zero = self.numeral(0);
                        // SAFETY: an array of this context and a place in it.
                        let item = unsafe { Z3_simplify(self.c, Z3_mk_select(self.c, items, zero)) };
                        let pushed = self.list_push(held, item)?;
                        self.made_of.insert(pushed, Made::Join(held, *next));
                        Ok(pushed)
                    });
                }
                joined
            }
            "seq.at" if arguments.len() == 2 => (|| {
                let (array, length) = (self.list_array(arguments[0])?, self.list_length(arguments[0])?);
                // SAFETY: an array and a place of this context.
                let item = unsafe { Z3_mk_select(self.c, array, arguments[1]) };
                let unit = self.list_unit(item)?;
                let sort = self.sort_of(arguments[0]);
                let empty = self.list_empty(sort)?;
                let inside = self.in_range(arguments[1], length);
                // SAFETY: terms of this context.
                self.made(unsafe { Z3_mk_ite(self.c, inside, unit, empty) }, "an item")
            })(),
            "seq.update" if arguments.len() == 3 => (|| {
                let (array, length) = (self.list_array(arguments[0])?, self.list_length(arguments[0])?);
                let unit = self.list_array(arguments[2])?;
                let zero = self.numeral(0);
                // SAFETY: arrays and places of this context.
                let replaced = unsafe {
                    let item = Z3_mk_select(self.c, unit, zero);
                    Z3_mk_store(self.c, array, arguments[1], item)
                };
                let sort = self.sort_of(arguments[0]);
                let made = self.list_make(sort, replaced, length)?;
                let inside = self.in_range(arguments[1], length);
                // SAFETY: terms of this context.
                self.made(unsafe { Z3_mk_ite(self.c, inside, made, arguments[0]) }, "an update")
            })(),
            "seq.extract" if arguments.len() == 3 => (|| {
                let (array, length) = (self.list_array(arguments[0])?, self.list_length(arguments[0])?);
                let (from, most) = (arguments[1], arguments[2]);
                let (zero, int) = (self.numeral(0), self.sorts["Int"]);
                let place = self.fresh("list.at", int);
                // SAFETY: terms of this context.
                let (held, size) = unsafe {
                    let c = self.c;
                    let shifted = [place, from];
                    let held = Z3_mk_select(c, array, Z3_mk_add(c, 2, shifted.as_ptr()));
                    let rest = [length, from];
                    let rest = Z3_mk_sub(c, 2, rest.as_ptr());
                    let shorter = Z3_mk_ite(c, Z3_mk_le(c, most, rest), most, rest);
                    let inside = [Z3_mk_le(c, zero, from), Z3_mk_lt(c, from, length), Z3_mk_gt(c, most, zero)];
                    (held, Z3_mk_ite(c, Z3_mk_and(c, 3, inside.as_ptr()), shorter, zero))
                };
                let held = self.kept_inside(place, size, held);
                let moved = self.array_of("list.slice", &[array, from, size], place, held, &[])?;
                let sort = self.sort_of(arguments[0]);
                self.list_make(sort, moved, size)
            })(),
            "seq.contains" if arguments.len() == 2 => (|| {
                let Some([_, _, unit]) = whole.items() else {
                    return Err("a list that contains".to_owned());
                };
                let Some([_, item]) = unit.items().filter(|_| unit.head() == Some("seq.unit")) else {
                    return Err(format!("a list that contains more than one item in {whole}"));
                };
                let item = self.term(item)?;
                let (array, length) = (self.list_array(arguments[0])?, self.list_length(arguments[0])?);
                let int = self.sorts["Int"];
                let place = self.fresh("list.at", int);
                let inside = self.in_range(place, length);
                // SAFETY: terms of this context.
                let built = unsafe {
                    let c = self.c;
                    let held = [inside, Z3_mk_eq(c, Z3_mk_select(c, array, place), item)];
                    Z3_mk_exists_const(c, 0, 1, [place].as_ptr(), 0, std::ptr::null(), Z3_mk_and(c, 2, held.as_ptr()))
                };
                self.made(built, "a membership")
            })(),
            "seq.indexof" | "seq.prefixof" | "seq.suffixof" => Err(format!("no list operation {head}")),
            _ => return None,
        })
    }

    /// The element sort of the sequence sort `sort`.
    fn element(&self, sort: Ptr) -> Result<Ptr, String> {
        let declared = self.listed.get(&sort).map(|info| info.element);

        declared.or_else(|| self.lists.get(&sort).copied()).ok_or_else(|| "a list was expected".to_owned())
    }

    /// The text that names `sort`, for the datatypes made over it.
    fn named(&mut self, sort: Ptr) -> Result<Term, String> {
        if let Some((name, _)) = self.sorts.iter().find(|(_, found)| **found == sort) {
            return Ok(Term::atom(name));
        }
        if let Some(((head, sorts), _)) = self.instances.iter().find(|(_, found)| **found == sort) {
            let (head, sorts) = (head.clone(), sorts.clone());
            let mut items = vec![Term::atom(&head)];
            for sort in sorts {
                items.push(self.named(sort)?);
            }
            return Ok(Term::list(items));
        }
        let element = self.element(sort)?;

        Ok(Term::list(vec![Term::atom("Seq"), self.named(element)?]))
    }

    pub(crate) fn command(&mut self, command: &Term) -> Result<(), String> {
        self.built.clear();
        let items = command.items().ok_or("a command that is a name")?;
        let name = items.get(1).and_then(Term::name).unwrap_or_default();
        match command.head().unwrap_or_default() {
            "set-logic" | "set-option" => {}
            "push" => {
                self.claims.push(Vec::new());
                self.scopes.push(Vec::new());
                self.stated.push(HashMap::new());
                self.tellings.push(Vec::new());
                self.filters.push(Vec::new());
                self.pairs.push(Vec::new());
            }
            "pop" => {
                self.claims.pop();
                for (name, _) in self.scopes.pop().unwrap_or_default() {
                    self.globals.remove(&name);
                }
                self.stated.pop();
                self.tellings.pop();
                self.filters.pop();
                self.pairs.pop();
            }
            "declare-sort" => {
                // SAFETY: a new sort of this context.
                let sort = unsafe { Z3_mk_uninterpreted_sort(self.c, self.symbol(name)) };
                self.sorts.insert(name.to_owned(), sort);
            }
            "define-sort" => {
                let sort = self.sort(&items[3], &HashMap::new())?;
                self.sorts.insert(name.to_owned(), sort);
            }
            "declare-datatype" => self.datatype(name, &items[2])?,
            "declare-const" => {
                let sort = self.sort(&items[2], &HashMap::new())?;
                // SAFETY: a sort of this context.
                let constant = unsafe { Z3_mk_const(self.c, self.symbol(name), sort) };
                self.globals.insert(name.to_owned(), Global::Constant(constant));
                self.state_kept(constant, &[], constant, &[], &[])?;
                if let Some(scope) = self.scopes.last_mut() {
                    scope.push((name.to_owned(), constant));
                }
            }
            "declare-fun" => {
                let domain: Vec<Ptr> = items[2]
                    .items()
                    .unwrap_or_default()
                    .iter()
                    .map(|of| self.sort(of, &HashMap::new()))
                    .collect::<Result<_, _>>()?;
                let range = self.sort(&items[3], &HashMap::new())?;
                let symbol = self.symbol(name);
                // SAFETY: sorts of this context.
                let function = unsafe { Z3_mk_func_decl(self.c, symbol, count(&domain), domain.as_ptr(), range) };
                self.globals.insert(name.to_owned(), Global::Function(function));
            }
            // The text of an int, until a question needs its digits: a function of the int, which is all most laws
            // over a class with an int in its hash need and which the solver proves in a few steps.
            "define-fun" if name == "int.text" && !self.exact_text => {
                let int = self.sorts["Int"];
                let string = self.sorts["String"];
                // SAFETY: sorts of this context.
                let function = unsafe { Z3_mk_func_decl(self.c, self.symbol(name), 1, [int].as_ptr(), string) };
                self.globals.insert(name.to_owned(), Global::Function(function));
            }
            "define-fun" => {
                self.globals
                    .insert(name.to_owned(), Global::Written(items[2].clone(), items[4].clone(), self.written.len()));
                let mut named = HashSet::new();
                items[4].atoms(&mut named);
                if named.iter().any(|named| BUILDING.contains(named) || self.builds.contains(*named)) {
                    self.builds.insert(name.to_owned());
                }
                let names = items[2].items().unwrap_or_default().iter();
                let names = names.filter_map(|row| row.items()?.first()?.name().map(str::to_owned)).collect();
                self.written.insert(name.to_owned(), (names, items[4].clone()));
            }
            "define-over" => {
                let over = Over::of(command).ok_or("a fold that is none")?;
                self.overs.insert(name.to_owned(), over);
                self.builds.insert(name.to_owned());
            }
            "declare-fun-rec" => {
                let mark = (self.bound.len(), self.binders.len());
                let parameters = self.bind(&items[2])?;
                self.bound.truncate(mark.0);
                self.binders.truncate(mark.1);
                let function = self.recursive(name, &parameters, &items[3])?;
                self.tied.insert(name.to_owned(), function);
            }
            "define-fun-rec" => {
                let mark = (self.bound.len(), self.binders.len());
                let mut parameters = self.bind(&items[2])?;
                let function = match self.tied.get(name) {
                    Some(function) => *function,
                    None => self.recursive(name, &parameters, &items[3])?,
                };
                let body = self.term(&items[4]);
                self.bound.truncate(mark.0);
                self.binders.truncate(mark.1);
                let body = body?;
                // SAFETY: the function's own parameters and a body of its range.
                unsafe { Z3_add_rec_def(self.c, function, count(&parameters), parameters.as_mut_ptr(), body) };
                // Its own calls in its body say nothing of it, and where it does work on texts, each of them does.
                self.recursions.insert(function, false);
                if self.reach(body).texts {
                    self.recursions.insert(function, true);
                    self.reaches.clear();
                }
            }
            term::DEEPER => self.command(&items[1])?,
            "lemma" => self.lemma(&items[1], &items[2..])?,
            "assert" => {
                let claim = self.term(&items[1])?;
                self.assert(claim);
            }
            other => return Err(format!("no command {other}")),
        }

        Ok(())
    }

    /// Asserts `claim` where each of `steps` is proven, each the commands of one check in a scope of its own.
    fn lemma(&mut self, claim: &Term, steps: &[Term]) -> Result<(), String> {
        let proof = Term::list(steps.to_vec());
        if !self.lemmas.contains_key(&proof) {
            let within = self.within.take();
            // A lemma holds of every value, so it is asked without what the case asserts.
            let claims = std::mem::replace(&mut self.claims, vec![Vec::new()]);
            let stated = std::mem::replace(&mut self.stated, vec![HashMap::new()]);
            let filters = std::mem::replace(&mut self.filters, vec![Vec::new()]);
            let pairs = std::mem::replace(&mut self.pairs, vec![Vec::new()]);
            let tellings = std::mem::replace(&mut self.tellings, vec![Vec::new()]);
            let mut proven = true;
            for step in steps {
                self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
                step.items().unwrap_or_default().iter().try_for_each(|command| self.command(command))?;
                proven &= matches!(self.check(Asked::Proof, &mut LEMMA_STEPS.clone()), Answer::Proven);
                self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
            }
            self.claims = claims;
            self.stated = stated;
            self.filters = filters;
            self.pairs = pairs;
            self.tellings = tellings;
            self.within = within;
            self.lemmas.insert(proof.clone(), proven);
        }
        if self.lemmas[&proof] {
            let claim = self.term(claim)?;
            self.assert(claim);
        }

        Ok(())
    }

    /// The function of a recursive method, which its own body and each method of its cycle call.
    fn recursive(&mut self, name: &str, parameters: &[Ptr], range: &Term) -> Result<Ptr, String> {
        let domain: Vec<Ptr> = parameters.iter().map(|parameter| self.sort_of(*parameter)).collect();
        let range = self.sort(range, &HashMap::new())?;
        let symbol = match self.full {
            0 => self.kept(name),
            full => self.kept(&format!("{name}!full{full}")),
        };
        // SAFETY: sorts of this context.
        let function = unsafe { Z3_mk_rec_func_decl(self.c, symbol, count(&domain), domain.as_ptr(), range) };
        self.globals.insert(name.to_owned(), Global::Function(function));
        self.recursions.insert(function, true);

        Ok(function)
    }

    /// Holds each list of `term` to `length` elements at most: itself, or a field of the one case its datatype has.
    fn shorten(&mut self, term: Ptr, length: u32, depth: usize) -> Result<(), String> {
        let sort = self.sort_of(term);
        if self.listed.contains_key(&sort) {
            let held = self.list_length(term)?;
            let most = c_string(&length.to_string());
            // SAFETY: a length of this context, held to a number.
            unsafe {
                let most = Z3_mk_numeral(self.c, most.as_ptr(), self.sorts["Int"]);
                self.limits.push(Z3_mk_le(self.c, held, most));
            }
            return Ok(());
        }
        let one = |data: &&Data| data.constructors.keys().filter(|name| !name.ends_with(BASE)).count() == 1;
        let Some(data) = self.data.get(&sort).filter(one).filter(|_| depth > 0) else {
            return Ok(());
        };
        for accessor in data.fields.values().flatten().copied().collect::<Vec<_>>() {
            let field = self.app(accessor, &[term])?;
            self.shorten(field, length, depth - 1)?;
        }

        Ok(())
    }

    /// Closes the scope of the last case, and opens one for the commands of `case`.
    pub(crate) fn open(&mut self, case: &[Term]) -> Result<(), String> {
        self.reopen()?;

        case.iter().try_for_each(|command| self.command(command))
    }

    /// Closes the scope of the last case, and opens an empty one.
    fn reopen(&mut self) -> Result<(), String> {
        let scope = |head: &str| Term::list(vec![Term::atom(head), Term::atom("1")]);
        while self.scopes.len() > 1 {
            self.command(&scope("pop"))?;
        }
        self.limits.clear();

        self.command(&scope("push"))
    }

    /// Opens the scope of `case` with each list held to `length` elements, so what holds at each of its places is written
    /// out. Gives whether the case holds a list to shorten.
    fn open_within(&mut self, case: &[Term], length: u32) -> Result<bool, String> {
        self.reopen()?;
        self.within = Some(length);
        let built = case.iter().try_for_each(|command| self.command(command));
        let constants: Vec<Ptr> = self.scopes.last().into_iter().flatten().map(|(_, constant)| *constant).collect();
        let shortened = constants.into_iter().try_for_each(|constant| self.shorten(constant, length, 2));
        self.within = None;
        built.and(shortened)?;
        let limits = std::mem::take(&mut self.limits);
        let shortens = !limits.is_empty();
        for limit in limits {
            self.assert(limit);
        }

        Ok(shortens)
    }

    /// Asks `case`, a scope's commands, again with each list held to `length` elements. Only a value it finds counts. None
    /// where the case holds no list to shorten, so the same question is not asked again.
    pub(crate) fn check_within(
        &mut self,
        case: &[Term],
        length: u32,
        left: &mut u64,
    ) -> Result<Option<Answer>, String> {
        Ok(self.open_within(case, length)?.then(|| self.check(Asked::Values, left)))
    }

    /// Each constant of `case`, whose scope is open, by its name and with the facts of it, where those are all its
    /// question states beside its claim: what the type of each constant says of its values. None where the question also
    /// states what a method or a list holds.
    pub(crate) fn types_alone<'case>(&mut self, case: &'case [Term]) -> Option<Vec<(&'case str, Vec<&'case Term>)>> {
        let (_, facts) = case.split_last()?;
        let mut types: Vec<(&str, Vec<&Term>)> = Vec::new();
        let mut asserted = 0;
        for fact in facts {
            if let (Some("declare-const"), Some([_, name, _])) = (fact.head(), fact.items()) {
                types.push((name.name()?, vec![fact]));
                continue;
            }
            let mut named = HashSet::new();
            fact.atoms(&mut named);
            let mut of = types.iter_mut().filter(|(name, _)| named.contains(name));
            match (fact.head(), of.next(), of.next()) {
                (Some("assert"), Some((_, facts)), None) => facts.push(fact),
                _ => return None,
            }
            asserted += 1;
        }
        let claims: Vec<Ptr> = self.claims.iter().flatten().copied().collect();
        let alone = claims.len() == asserted + 1
            && self.tellings.iter().all(Vec::is_empty)
            && !claims.into_iter().any(|claim| self.reach(claim).recursion);
        types.retain(|(_, facts)| facts.len() > 1);

        alone.then_some(types)
    }

    /// Whether the solver refuses `facts` alone, in a new scope.
    pub(crate) fn refuses(&mut self, facts: &[Term], left: &mut u64) -> Result<bool, String> {
        self.open(facts)?;

        Ok(self.refused(left))
    }

    /// Whether the facts of `case`, the commands of the scope just proven, contradict each other: asked again in a new
    /// scope with the case's claim held the other way round, the solver refuses that too. Such a proof is worth nothing.
    pub(crate) fn contradicts(&mut self, case: &[Term], left: &mut u64) -> Result<bool, String> {
        let Some((goal, facts)) = case.split_last() else {
            return Ok(false);
        };
        let Some([_, claim]) = goal.items() else {
            return Ok(false);
        };
        let negated = Term::list(vec![Term::atom("not"), claim.clone()]);
        self.open(facts)?;
        self.command(&Term::list(vec![Term::atom("assert"), negated]))?;

        Ok(self.refused(left))
    }

    /// Whether the solver refuses what the open scope holds. No value of a text is read from its answer, so a question
    /// that works on no texts needs their theory for neither answer.
    fn refused(&mut self, left: &mut u64) -> bool {
        let claims = self.asserted(Asked::Proof, left);
        let texts = claims.iter().any(|claim| self.reach(*claim).texts);

        matches!(self.solve_with(Asked::Proof, &claims, texts, left), Answer::Proven)
    }

    /// Values that break the last broken case with each int near 0, and as many 0, and texts empty, as can be, or `None` where
    /// none is found: a developer reads a small value faster than the first one the solver met. `case` is the case's
    /// commands, and `within` the length of the lists the values were found in. The search takes what is `left` at most, and ends with the smallest values found until then.
    pub(crate) fn smallest(
        &mut self,
        case: &[Term],
        within: Option<u32>,
        left: &mut u64,
    ) -> Result<Option<Vec<Value>>, String> {
        match within {
            Some(length) => drop(self.open_within(case, length)?),
            None => self.open(case)?,
        }
        let constants: Vec<Ptr> = self.scopes.last().into_iter().flatten().map(|(_, constant)| *constant).collect();
        let (mut plain, mut lists) = (Vec::new(), Vec::new());
        for constant in constants {
            self.leaves(constant, 3, &mut plain, &mut lists)?;
        }
        let int = self.sorts["Int"];
        let ints: Vec<Ptr> = plain.iter().copied().filter(|held| self.sort_of(*held) == int).collect();
        for bound in [1, 16, 1024] {
            self.claims.push(Vec::new());
            let (low, high) = (self.numeral(-bound), self.numeral(bound));
            for &int in &ints {
                // SAFETY: ints of this context.
                let within = unsafe { [Z3_mk_le(self.c, low, int), Z3_mk_le(self.c, int, high)] };
                for claim in within {
                    self.assert(claim);
                }
            }
            for &(list, most) in &lists {
                let (length, most) = (self.list_length(list)?, self.numeral(most));
                // SAFETY: a length and a number of this context.
                let short = unsafe { Z3_mk_le(self.c, length, most) };
                self.assert(short);
            }
            let mut found = match self.check(Asked::Values, left) {
                Answer::Broken(values) => Some(values),
                _ => None,
            };
            for &held in plain.iter().take(if found.is_some() { 16 } else { 0 }) {
                let is_int = self.sort_of(held) == int;
                // A text is only tried empty, and an int is also tried above 0.
                for zero in [true, false].into_iter().filter(|zero| *zero || is_int) {
                    // SAFETY: a value of this context and one of its sort.
                    let small = unsafe {
                        let none = if is_int { self.numeral(0) } else { Z3_mk_string(self.c, c"".as_ptr()) };
                        if zero { Z3_mk_eq(self.c, held, none) } else { Z3_mk_le(self.c, none, held) }
                    };
                    self.claims.push(vec![small]);
                    match self.check(Asked::Values, left) {
                        Answer::Broken(values) => {
                            found = Some(values);
                            break;
                        }
                        _ => drop(self.claims.pop()),
                    }
                }
            }
            self.claims.truncate(self.scopes.len());
            if found.is_some() {
                return Ok(found);
            }
        }

        Ok(None)
    }

    fn numeral(&self, value: i64) -> Ptr {
        let digits = c_string(&value.to_string());
        // SAFETY: a numeral of this context's ints.
        unsafe { Z3_mk_numeral(self.c, digits.as_ptr(), self.sorts["Int"]) }
    }

    /// Each int and each text that `term` is or holds, through at most `depth` fields and the first items of a list, and
    /// each list with the items it may have: none where it is too deep to look at its items.
    fn leaves(
        &mut self,
        term: Ptr,
        depth: usize,
        plain: &mut Vec<Ptr>,
        lists: &mut Vec<(Ptr, i64)>,
    ) -> Result<(), String> {
        let sort = self.sort_of(term);
        if sort == self.sorts["Int"] || sort == self.sorts["String"] {
            plain.push(term);
            return Ok(());
        }
        let is_list = self.listed.contains_key(&sort);
        if is_list {
            lists.push((term, if depth == 0 { 0 } else { 3 }));
        }
        if depth == 0 {
            return Ok(());
        }
        if is_list {
            let array = self.list_array(term)?;
            for place in 0..3 {
                let place = self.numeral(place);
                // SAFETY: an array of this context and a place in it.
                let item = unsafe { Z3_mk_select(self.c, array, place) };
                let item = self.made(item, "an item")?;
                self.leaves(item, depth - 1, plain, lists)?;
            }
            return Ok(());
        }
        let Some(data) = self.data.get(&sort) else {
            return Ok(());
        };
        let held_keys = data.accessors.get("Map.keys").copied().zip(data.accessors.get("Map.at").copied());
        let mut fields: Vec<(&String, &Vec<Ptr>)> = data.fields.iter().collect();
        fields.sort_by_key(|(name, _)| *name);
        let accessors: Vec<Ptr> = fields.into_iter().flat_map(|(_, accessors)| accessors.clone()).collect();
        if held_keys.is_some() {
            // The keys are no value of the map, and its places hold what it is.
            return Ok(());
        }
        for accessor in accessors {
            let field = self.app(accessor, &[term])?;
            self.leaves(field, depth - 1, plain, lists)?;
        }

        Ok(())
    }

    /// Whether `values`, which break a case, still break it where each method is written out in full for them: its
    /// constants are fixed to those values, and `definitions` are built again as written, so a method that calls itself
    /// is its own definition and not a few calls of it. `case` is the case's commands as written.
    pub(crate) fn confirm(
        &mut self,
        definitions: &[Term],
        case: &[Term],
        values: &[Value],
        left: &mut u64,
    ) -> Result<bool, String> {
        let mut confirmed = false;
        for within in [None, Some(8)] {
            self.reopen()?;
            let globals = self.globals.clone();
            let written = self.written.clone();
            let tied = self.tied.clone();
            let overs = std::mem::take(&mut self.overs);
            self.fulls += 1;
            self.full = self.fulls;
            self.within = within;
            let built = definitions.iter().chain(case).try_for_each(|command| self.command(command));
            self.within = None;
            self.full = 0;
            let answer = built.map(|()| {
                for value in values {
                    if let Some(Global::Constant(constant)) = self.globals.get(&value.name) {
                        // SAFETY: a constant and a value of its sort, both of this context.
                        let equal = unsafe { Z3_mk_eq(self.c, *constant, value.term) };
                        self.assert(equal);
                    }
                }
                for limit in std::mem::take(&mut self.limits) {
                    self.assert(limit);
                }
                self.check(Asked::Confirmed, left)
            });
            self.reopen()?;
            self.globals = globals;
            self.written = written;
            self.tied = tied;
            self.overs = overs;
            match answer? {
                Answer::Broken(_) => confirmed = true,
                Answer::Proven => {}
                Answer::Unknown(_) => continue,
            }
            break;
        }

        Ok(confirmed)
    }

    /// Adds `claim` to what the open scope asserts.
    fn assert(&mut self, claim: Ptr) {
        if let Some(claims) = self.claims.last_mut() {
            claims.push(claim);
        }
    }

    /// The steps Z3 has counted in the context of `solver` since it was last asked, the measure its limit is in: read
    /// once after each check.
    fn used(&mut self, solver: Ptr) -> u64 {
        // Z3 5.5.0 corrupts memory when two threads read statistics at once, each of its own context.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _held = ONE_AT_A_TIME.lock();
        // SAFETY: statistics of this solver, held while this call reads them.
        unsafe {
            let stats = Z3_solver_get_statistics(self.c, solver);
            Z3_stats_inc_ref(self.c, stats);
            let mut steps = 0;
            for at in 0..Z3_stats_size(self.c, stats) {
                if text(Z3_stats_get_key(self.c, stats, at)) == "rlimit count" {
                    steps = if Z3_stats_is_uint(self.c, stats, at) {
                        u64::from(Z3_stats_get_uint_value(self.c, stats, at))
                    } else {
                        Z3_stats_get_double_value(self.c, stats, at) as u64
                    };
                }
            }
            Z3_stats_dec_ref(self.c, stats);

            steps.saturating_sub(std::mem::replace(&mut self.seen, steps))
        }
    }

    /// `claims`, with what the open scopes tell of each array they name, and the filters of one list among them.
    fn told(&mut self, mut claims: Vec<Ptr>) -> (Vec<Ptr>, Vec<Pair>) {
        let mut waiting: Vec<(Vec<Vec<Ptr>>, Ptr)> = self.tellings.iter().flatten().cloned().collect();
        let (mut named, mut read) = (HashSet::new(), 0);
        let holds = |named: &HashSet<Ptr>, rows: &[Vec<Ptr>]| {
            rows.iter().all(|row| row.iter().any(|name| named.contains(name)))
        };
        while read < claims.len() {
            // SAFETY: claims of this context.
            let new = unsafe { Z3_mk_and(self.c, count(&claims[read..]), claims[read..].as_ptr()) };
            read = claims.len();
            let names: HashSet<Ptr> = waiting.iter().flat_map(|(rows, _)| rows.iter().flatten().copied()).collect();
            let mut names: Vec<Ptr> = names.into_iter().filter(|name| !named.contains(name)).collect();
            names.retain(|name| self.holds(new, *name));
            named.extend(names);
            waiting.retain(|(rows, claim)| {
                let told = holds(&named, rows);
                claims.extend(told.then_some(*claim));
                !told
            });
        }
        let pairs = self.pairs.iter().flatten().filter(|pair| holds(&named, &pair.told_with)).cloned().collect();

        (claims, pairs)
    }

    /// What the open scopes assert and tell.
    ///
    /// Two filters of one list are one where no item tells them apart. Whether one does is asked first, and alone, where
    /// a proof is: among all the question holds, the solver tries much else before it.
    fn asserted(&mut self, asked: Asked, left: &mut u64) -> Vec<Ptr> {
        let stated: Vec<Ptr> = self.claims.iter().flatten().copied().collect();
        let (mut claims, pairs) = self.told(stated.clone());
        for pair in pairs {
            let mut alone = PAIR_STEPS.min(*left);
            let before = alone;
            let one = asked == Asked::Proof && {
                let apart = [stated.as_slice(), &self.told(vec![pair.apart]).0].concat();
                matches!(self.solve(asked, apart, &mut alone), Answer::Proven)
            };
            *left -= before - alone;
            // SAFETY: claims of this context.
            let either = unsafe { Z3_mk_or(self.c, 2, [pair.apart, pair.one].as_ptr()) };
            claims.push(if one { pair.one } else { either });
        }

        claims
    }

    /// Asks a new solver what the open scopes assert, within `left` steps of its own count, which no clock or load
    /// changes, and which its own come out of. It has seen no other question, so an answer never turns on the order of
    /// them, and it finds values that a solver asked one question after another does not. The solver reads a limit of 0
    /// as none, so nothing is asked where no step is left.
    pub(crate) fn check(&mut self, asked: Asked, left: &mut u64) -> Answer {
        let claims = self.asserted(asked, left);

        self.solve(asked, claims, left)
    }

    fn solve(&mut self, asked: Asked, claims: Vec<Ptr>, left: &mut u64) -> Answer {
        // The theory of texts costs each solver that has it, so only a question that works on texts is given one.
        let texts = asked != Asked::Proof || claims.iter().any(|claim| self.reach(*claim).texts);
        let answer = self.solve_with(asked, &claims, texts, left);

        // A value of a text is one only where that theory names it.
        match answer {
            Answer::Broken(_) if !texts => self.solve_with(asked, &claims, true, left),
            answer => answer,
        }
    }

    /// Asks a new solver `claims`, which has the theory of texts where `texts`.
    fn solve_with(&mut self, asked: Asked, claims: &[Ptr], texts: bool, left: &mut u64) -> Answer {
        if *left == 0 {
            return Answer::Unknown("canceled".to_owned());
        }
        // SAFETY: a solver of this context, held until its answer is read, its parameters, and claims of this context.
        let solver = unsafe {
            let solver = match asked {
                Asked::Proof => Z3_mk_simple_solver(self.c),
                Asked::Values | Asked::Confirmed => Z3_mk_solver(self.c),
            };
            Z3_solver_inc_ref(self.c, solver);
            let params = Z3_mk_params(self.c);
            Z3_params_inc_ref(self.c, params);
            let steps = u32::try_from(*left).unwrap_or(u32::MAX);
            Z3_params_set_uint(self.c, params, Z3_mk_string_symbol(self.c, c"rlimit".as_ptr()), steps);
            let extensional = Z3_mk_string_symbol(self.c, c"array.extensional".as_ptr());
            Z3_params_set_bool(self.c, params, extensional, asked != Asked::Values);
            if !texts {
                let theory = Z3_mk_string_symbol(self.c, c"string_solver".as_ptr());
                Z3_params_set_symbol(self.c, params, theory, Z3_mk_string_symbol(self.c, c"none".as_ptr()));
            }
            Z3_solver_set_params(self.c, solver, params);
            Z3_params_dec_ref(self.c, params);
            for claim in claims {
                Z3_solver_assert(self.c, solver, *claim);
            }
            solver
        };
        // SAFETY: the solver made above.
        let answer = match unsafe { Z3_solver_check(self.c, solver) } {
            UNSAT => Answer::Proven,
            SAT => Answer::Broken(self.values(solver)),
            // SAFETY: the solver just asked.
            _ => Answer::Unknown(text(unsafe { Z3_solver_get_reason_unknown(self.c, solver) })),
        };
        *left = left.saturating_sub(self.used(solver));
        // SAFETY: the solver, not used again.
        unsafe { Z3_solver_dec_ref(self.c, solver) };

        answer
    }

    /// The values `solver` found for the constants of the open scope.
    fn values(&self, solver: Ptr) -> Vec<Value> {
        // SAFETY: a solver of this context, whose last answer was a model, and the model while this call reads it.
        unsafe {
            let model = Z3_solver_get_model(self.c, solver);
            if model.is_null() {
                return Vec::new();
            }
            Z3_model_inc_ref(self.c, model);
            let mut values = Vec::new();
            for (name, constant) in self.scopes.last().into_iter().flatten() {
                let mut term = std::ptr::null_mut();
                if Z3_model_eval(self.c, model, *constant, true, &raw mut term) {
                    let text = text(Z3_ast_to_string(self.c, term)).replace('\n', " ");
                    values.push(Value { name: name.clone(), text, term });
                }
            }
            Z3_model_dec_ref(self.c, model);

            values
        }
    }
}

/// The rows of names that what is stated of `named` is told with: none where it is of `names` a question binds, since it
/// stands nowhere as itself there.
fn told_with(names: &[Ptr], named: &[Ptr]) -> Vec<Vec<Ptr>> {
    if names.is_empty() { vec![named.to_vec()] } else { Vec::new() }
}

/// `term` with each parameter's name in the place of the sort it stands for.
fn resolved(term: &Term, names: &HashMap<String, Term>) -> Term {
    match term {
        Term::Atom(name) => names.get(&**name).cloned().unwrap_or_else(|| term.clone()),
        Term::List(items) => Term::list(items.iter().map(|item| resolved(item, names)).collect()),
    }
}

/// The names a `forall` binds and the lists their places are in, when its claim holds only where each name is a place
/// of a list: `0 <= i`, and `i < seq.len list` or `i < j` for a `j` that is one.
pub(super) fn places<'term>(rows: &'term Term, body: &'term Term) -> Option<(Vec<&'term str>, Vec<Term>)> {
    let names: Vec<&str> = rows
        .items()?
        .iter()
        .map(|row| match row.items()? {
            [name, of] if of.name() == Some("Int") => name.name(),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let mut body = body;
    if let Some([bang, inner, ..]) = body.items()
        && bang.name() == Some("!")
    {
        body = inner;
    }
    let mut lets: HashMap<&str, &Term> = HashMap::new();
    while let Some([head, bound, inner]) = body.items()
        && head.name() == Some("let")
    {
        for row in bound.items()? {
            if let [name, value] = row.items()? {
                lets.insert(name.name()?, value);
            }
        }
        body = inner;
    }
    let [implies, guard, _] = body.items()? else {
        return None;
    };
    if implies.name() != Some("=>") {
        return None;
    }
    let mut claims = vec![guard];
    let mut orders: Vec<(&Term, &Term, bool)> = Vec::new();
    while let Some(claim) = claims.pop() {
        match claim {
            Term::Atom(name) => claims.extend(lets.get(&**name).copied()),
            Term::List(items) => match (claim.head(), &items[1..]) {
                (Some("and"), parts) => claims.extend(parts),
                (Some("<"), [less, more]) => orders.push((less, more, true)),
                (Some("<="), [less, more]) => orders.push((less, more, false)),
                _ => {}
            },
        }
    }
    let mut lists = Vec::new();
    let (mut below, mut above): (HashSet<&str>, HashSet<&str>) = (HashSet::new(), HashSet::new());
    for _ in 0..names.len() {
        for (less, more, strict) in &orders {
            if let Some(name) = more.name()
                && (less.name() == Some("0") || less.name().is_some_and(|less| *strict && below.contains(less)))
            {
                below.insert(name);
            }
            if let Some(name) = less.name()
                && *strict
            {
                if let Some([length, list]) = more.items()
                    && length.name() == Some("seq.len")
                    && above.insert(name)
                {
                    lists.push(list.clone());
                } else if more.name().is_some_and(|more| above.contains(more)) {
                    above.insert(name);
                }
            }
        }
    }

    names.iter().all(|name| below.contains(name) && above.contains(name)).then_some((names, lists))
}

/// Each constructor of a datatype's body, with its fields.
fn rows(body: &Term) -> Result<Rows, String> {
    body.items()
        .ok_or("a datatype with no constructors")?
        .iter()
        .map(|row| {
            let items = row.items().ok_or("a constructor that is a name")?;
            let name = items.first().and_then(Term::name).ok_or("a constructor with no name")?;
            let fields = items[1..]
                .iter()
                .map(|field| match field.items() {
                    Some([Term::Atom(field), of]) => Ok((field.to_string(), of.clone())),
                    _ => Err("a field with no sort".to_owned()),
                })
                .collect::<Result<_, _>>()?;

            Ok((name.to_owned(), fields))
        })
        .collect()
}
