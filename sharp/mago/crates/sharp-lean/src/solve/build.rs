//! Builds each command's terms through Z3's API, with one datatype for each instance of `Res`, `Option` and `Map`.

#![allow(unsafe_code)]

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_uint;

use super::term::Term;
use crate::z3::*;

pub(crate) enum Answer {
    Proven,
    Broken(String),
    Unknown(String),
}

#[derive(Clone, Copy)]
struct Constructor {
    function: Ptr,
    tester: Ptr,
}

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
    /// The values of the last broken case's constants.
    values: Vec<(String, Ptr)>,
    /// This solver's own mark on each name its context keeps, apart from each earlier solver's.
    mark: u32,
    /// The steps the solver had counted when last read.
    seen: u64,
    /// Which writing out in full this is, which names its recursive methods apart, and none outside one.
    full: u32,
    fulls: u32,
    solver: Ptr,
    /// In the order of their names, so a sort two names mean is always named by the first.
    sorts: BTreeMap<String, Ptr>,
    generics: HashMap<String, (Vec<String>, Term)>,
    instances: HashMap<(String, Vec<Ptr>), Ptr>,
    data: HashMap<Ptr, Data>,
    constructors: HashMap<String, Constructor>,
    globals: HashMap<String, Global>,
    /// The function of each method of a cycle, declared before the methods that call it.
    tied: HashMap<String, Ptr>,
    bound: Vec<(String, Ptr)>,
    /// The constants each open scope declares, whose values show how a law fails.
    scopes: Vec<Vec<(String, Ptr)>>,
    /// The sorts that stand for a datatype not yet declared.
    open: HashSet<Ptr>,
    pending: Vec<Pending>,
    /// The sorts of the lists.
    lists: HashSet<Ptr>,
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
    /// The function a product of two unknowns is.
    /// The definitions whose body holds a product, which are written out again at each call.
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
    pub(crate) fn new(context: &Context) -> Builder {
        context.1.set(context.1.get() + 1);
        // SAFETY: each handle comes from the call that makes it, and lives as long as the context.
        unsafe {
            let c = context.0;
            let solver = Z3_mk_solver(c);
            Z3_solver_inc_ref(c, solver);
            let sorts = [("Bool", Z3_mk_bool_sort(c)), ("Int", Z3_mk_int_sort(c)), ("String", Z3_mk_string_sort(c))]
                .into_iter()
                .map(|(name, sort)| (name.to_owned(), sort))
                .collect();

            Builder {
                mark: context.1.get(),
                seen: 0,
                values: Vec::new(),
                full: 0,
                fulls: 0,
                c,
                solver,
                sorts,
                generics: HashMap::new(),
                instances: HashMap::new(),
                data: HashMap::new(),
                constructors: HashMap::new(),
                globals: HashMap::new(),
                tied: HashMap::new(),
                bound: Vec::new(),
                scopes: vec![Vec::new()],
                open: HashSet::new(),
                pending: Vec::new(),
                lists: HashSet::new(),
                listed: HashMap::new(),
                injections: HashMap::new(),
                exact_text: std::env::var_os("SHARP_Z3_EXACT").is_some(),
                list_of: HashMap::new(),
                junk: HashMap::new(),
                merged: HashMap::new(),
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
        self.instances.insert(key.clone(), forward);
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
                    held |= self.lists.contains(&sort) && self.open.contains(&sort);
                }
                based |= !held;
            }
            if !based {
                waiting.rows.push((format!("{}.none", waiting.name), Vec::new()));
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

    pub(crate) fn is_exact_text(&self) -> bool {
        self.exact_text
    }

    /// Makes `int.text` the digits of the int, for the definitions it is given next.
    pub(crate) fn exact_text(&mut self) {
        self.exact_text = true;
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
        // SAFETY: a function and terms of this context.
        let term = unsafe { Z3_mk_app(self.c, function, count(arguments), arguments.as_ptr()) };
        self.made(term, "an application")
    }

    /// A parameter or bound name's own constant, apart from every other.
    fn fresh(&mut self, name: &str, sort: Ptr) -> Ptr {
        // SAFETY: Z3 copies the prefix.
        unsafe { Z3_mk_fresh_const(self.c, c_string(name).as_ptr(), sort) }
    }

    /// Binds each `(name sort)` of `rows` to its own constant.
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
        let outer = std::mem::take(&mut self.bound);
        let mark = self.bound.len();
        let parameters = self.bind(&rows);
        let body = parameters.and_then(|parameters| self.term(&body).map(|body| (parameters, body)));
        self.bound.truncate(mark);
        self.bound = outer;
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

    fn bind(&mut self, rows: &Term) -> Result<Vec<Ptr>, String> {
        let mut constants = Vec::new();
        for row in rows.items().into_iter().flatten() {
            let Some([Term::Atom(name), of]) = row.items() else {
                return Err("a binding with no sort".to_owned());
            };
            let sort = self.sort(of, &HashMap::new())?;
            let constant = self.fresh(name, sort);
            self.bound.push((name.to_string(), constant));
            constants.push(constant);
        }

        Ok(constants)
    }

    fn term(&mut self, term: &Term) -> Result<Ptr, String> {
        match term {
            Term::Atom(name) => self.name(name),
            Term::List(items) => self.form(term, items),
        }
    }

    fn terms(&mut self, items: &[Term]) -> Result<Vec<Ptr>, String> {
        items.iter().map(|item| self.term(item)).collect()
    }

    fn name(&mut self, name: &str) -> Result<Ptr, String> {
        if let Some((_, value)) = self.bound.iter().rev().find(|(bound, _)| bound == name) {
            return Ok(*value);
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
        if std::env::var_os("SHARP_Z3_PROFILE").is_none() {
            return self.shaped(whole, items);
        }
        let head = items.first().and_then(Term::name).unwrap_or("(").to_owned();
        let start = super::ask::spent();
        let before = PROFILE_CHILD.with(|child| child.replace(0.0));
        let built = self.shaped(whole, items);
        let total = super::ask::spent() - start;
        let own = total - PROFILE_CHILD.with(|child| child.get());
        PROFILE_CHILD.with(|child| child.set(before + total));
        let mut table = PROFILE.lock().unwrap();
        let entry = table.entry(head).or_insert((0.0, 0));
        entry.0 += own;
        entry.1 += 1;
        built
    }

    fn shaped(&mut self, whole: &Term, items: &[Term]) -> Result<Ptr, String> {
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
                self.bound.extend(bound);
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
                self.bound.push(((*name).to_owned(), place));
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
        let mark = self.bound.len();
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
        self.bound.truncate(mark);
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
                        self.bound.push((name.to_string(), subject));
                        None
                    }
                },
                Term::List(parts) => {
                    let name = parts.first().and_then(Term::name).unwrap_or_default();
                    let found = self.found(sort, name)?;
                    let accessors = self.data.get(&sort).and_then(|data| data.fields.get(name)).cloned();
                    for (part, accessor) in parts[1..].iter().zip(accessors.unwrap_or_default()) {
                        let value = self.app(accessor, &[subject])?;
                        self.bound.push((part.name().unwrap_or_default().to_owned(), value));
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
                // SAFETY: a test and two values of one sort.
                Some(test) => self.made(unsafe { Z3_mk_ite(self.c, test, then, value) }, "a match")?,
                None => then,
            };
        }

        Ok(value)
    }

    /// The definition `name` called with `arguments`, built again from its body, so each `forall` in it counts over
    /// the lists of this call.
    fn called(&mut self, name: &str, arguments: &[Ptr]) -> Option<Result<Ptr, String>> {
        self.within?;
        let (names, body) = self.written.get(name)?.clone();
        let outer = std::mem::replace(&mut self.bound, names.into_iter().zip(arguments.iter().copied()).collect());
        let built = self.term(&body);
        self.bound = outer;

        Some(built)
    }

    fn operation(&mut self, head: &str, whole: &Term, arguments: &[Ptr]) -> Result<Ptr, String> {
        if let Some(built) = self.called(head, arguments) {
            return built;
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
                "ite" => Z3_mk_ite(c, at(0)?, at(1)?, at(2)?),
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
        if self.open.contains(&element) {
            return Err("a list of a datatype not declared yet".to_owned());
        }
        let name = self.named(element)?.to_string();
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

    /// The array that holds the one value nothing is known of at every place, for lists of `element`.
    fn junk_array(&mut self, element: Ptr) -> Ptr {
        let junk = match self.junk.get(&element) {
            Some(junk) => *junk,
            None => {
                // SAFETY: a sort of this context.
                let junk = unsafe { Z3_mk_fresh_const(self.c, c"list.junk".as_ptr(), element) };
                self.junk.insert(element, junk);
                junk
            }
        };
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
        self.list_make(sort, array, one)
    }

    /// `list` with the one item of the list `unit` after its last: a write at the place after the last.
    fn list_push(&mut self, list: Ptr, unit: Ptr) -> Result<Ptr, String> {
        let (array, length) = (self.list_array(list)?, self.list_length(list)?);
        let items = self.list_array(unit)?;
        let (zero, one) = (self.numeral(0), self.numeral(1));
        // SAFETY: arrays and places of this context.
        let (written, total) = unsafe {
            let item = Z3_simplify(self.c, Z3_mk_select(self.c, items, zero));
            let sizes = [length, one];

            (Z3_mk_store(self.c, array, length, item), Z3_mk_add(self.c, 2, sizes.as_ptr()))
        };
        let sort = self.sort_of(list);
        self.list_make(sort, written, total)
    }

    fn list_join(&mut self, first: Ptr, second: Ptr) -> Result<Ptr, String> {
        let (before, after) = (self.list_array(first)?, self.list_array(second)?);
        let (left, right) = (self.list_length(first)?, self.list_length(second)?);
        let int = self.sorts["Int"];
        let place = self.fresh("list.at", int);
        // SAFETY: terms of this context.
        let (array, total) = unsafe {
            let c = self.c;
            let inside = Z3_mk_lt(c, place, left);
            let moved = [place, left];
            let shifted = Z3_mk_sub(c, 2, moved.as_ptr());
            let body = Z3_mk_ite(c, inside, Z3_mk_select(c, before, place), Z3_mk_select(c, after, shifted));
            let sizes = [left, right];

            (Z3_mk_lambda_const(c, 1, [place].as_ptr(), body), Z3_mk_add(c, 2, sizes.as_ptr()))
        };
        let sort = self.sort_of(first);
        self.list_make(sort, array, total)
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
        let int = self.sorts["Int"];
        let place = self.fresh("list.at", int);
        let inside = self.in_range(place, long);
        // SAFETY: terms of this context.
        let built = unsafe {
            let c = self.c;
            let same = Z3_mk_eq(c, Z3_mk_select(c, first, place), Z3_mk_select(c, second, place));
            let each = Z3_mk_forall_const(
                c,
                0,
                1,
                [place].as_ptr(),
                0,
                std::ptr::null(),
                Z3_mk_implies(c, inside, same),
            );
            let parts = [Z3_mk_eq(c, long, longer), each];
            Z3_mk_and(c, 2, parts.as_ptr())
        };
        self.made(built, "an equality of lists")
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
        let (key_sort, option) = unsafe {
            (Z3_get_array_sort_domain(self.c, at_sort), Z3_get_array_sort_range(self.c, at_sort))
        };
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
        let at = unsafe {
            let body = Z3_mk_ite(self.c, has, right, left);
            Z3_mk_lambda_const(self.c, 1, [key].as_ptr(), body)
        };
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
        let (before, length_a, length_b) = (self.list_array(keys_a)?, self.list_length(keys_a)?, self.list_length(keys_b)?);
        let zero = self.numeral(0);
        let place = self.fresh("map.place", int);
        // SAFETY: terms of this context.
        let (array, total) = unsafe {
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

            (Z3_mk_lambda_const(c, 1, [place].as_ptr(), body), Z3_mk_add(c, 2, sizes.as_ptr()))
        };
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
        let (key, entry) = unsafe {
            let key = Z3_mk_select(self.c, key_array, place);
            (key, Z3_mk_select(self.c, at, key))
        };
        let value = self.app(held, &[entry])?;
        let element = self.sort_of(value);
        // SAFETY: a place and a value of this context.
        let array = unsafe { Z3_mk_lambda_const(self.c, 1, [place].as_ptr(), value) };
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
                    joined = joined.and_then(|held| if single { self.list_push(held, *next) } else { self.list_join(held, *next) });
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
                let (moved, size) = unsafe {
                    let c = self.c;
                    let shifted = [place, from];
                    let moved = Z3_mk_lambda_const(
                        c,
                        1,
                        [place].as_ptr(),
                        Z3_mk_select(c, array, Z3_mk_add(c, 2, shifted.as_ptr())),
                    );
                    let rest = [length, from];
                    let rest = Z3_mk_sub(c, 2, rest.as_ptr());
                    let shorter = Z3_mk_ite(c, Z3_mk_le(c, most, rest), most, rest);
                    let inside = [Z3_mk_le(c, zero, from), Z3_mk_lt(c, from, length), Z3_mk_gt(c, most, zero)];
                    (moved, Z3_mk_ite(c, Z3_mk_and(c, 3, inside.as_ptr()), shorter, zero))
                };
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
        self.listed.get(&sort).map(|info| info.element).ok_or_else(|| "a list was expected".to_owned())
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
        let items = command.items().ok_or("a command that is a name")?;
        let name = items.get(1).and_then(Term::name).unwrap_or_default();
        match command.head().unwrap_or_default() {
            "set-logic" | "set-option" => {}
            "push" => {
                // SAFETY: the solver of this context.
                unsafe { Z3_solver_push(self.c, self.solver) };
                self.scopes.push(Vec::new());
            }
            "pop" => {
                // SAFETY: a scope was pushed.
                unsafe { Z3_solver_pop(self.c, self.solver, 1) };
                for (name, _) in self.scopes.pop().unwrap_or_default() {
                    self.globals.remove(&name);
                }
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
                let base = self.data.get(&sort).and_then(|data| {
                    data.constructors.iter().find(|(made, _)| made.ends_with(".none")).map(|(_, held)| held.tester)
                });
                if let Some(base) = base {
                    let is = self.app(base, &[constant])?;
                    // SAFETY: a claim of this context.
                    unsafe { Z3_solver_assert(self.c, self.solver, Z3_mk_not(self.c, is)) };
                }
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
                self.globals.insert(name.to_owned(), Global::Written(items[2].clone(), items[4].clone(), self.written.len()));
                if std::env::var_os("SHARP_Z3_EAGER").is_some() {
                    self.unwritten(name)?;
                }
                let names = items[2].items().unwrap_or_default().iter();
                let names = names.filter_map(|row| row.items()?.first()?.name().map(str::to_owned)).collect();
                self.written.insert(name.to_owned(), (names, items[4].clone()));
            }
            "declare-fun-rec" => {
                let mark = self.bound.len();
                let parameters = self.bind(&items[2])?;
                self.bound.truncate(mark);
                let function = self.recursive(name, &parameters, &items[3])?;
                self.tied.insert(name.to_owned(), function);
            }
            "define-fun-rec" => {
                let mark = self.bound.len();
                let mut parameters = self.bind(&items[2])?;
                let function = match self.tied.get(name) {
                    Some(function) => *function,
                    None => self.recursive(name, &parameters, &items[3])?,
                };
                let body = self.term(&items[4]);
                self.bound.truncate(mark);
                let body = body?;
                // SAFETY: the function's own parameters and a body of its range.
                unsafe { Z3_add_rec_def(self.c, function, count(&parameters), parameters.as_mut_ptr(), body) };
            }
            "lemma" => self.lemma(&items[1], &items[2..], false)?,
            "filter-lemma" => self.lemma(&items[1], &items[2..], true)?,
            "assert" => {
                let claim = self.term(&items[1])?;
                // SAFETY: a term of this context.
                unsafe { Z3_solver_assert(self.c, self.solver, claim) };
            }
            other => return Err(format!("no command {other}")),
        }

        Ok(())
    }

    /// Asserts `claim` where each of `steps` is proven, each the commands of one check in a scope of its own.
    fn lemma(&mut self, claim: &Term, steps: &[Term], alone: bool) -> Result<(), String> {
        let proof = Term::list(steps.to_vec());
        if !self.lemmas.contains_key(&proof) {
            let within = self.within.take();
            let mut proven = true;
            // A filter's step holds of every value, so a solver of its own asks it, without what the case asks, which
            // its steps run out of time beside.
            let asked = self.solver;
            if alone {
                // SAFETY: a solver of this context, released once the steps are asked.
                self.solver = unsafe {
                    let solver = Z3_mk_solver(self.c);
                    Z3_solver_inc_ref(self.c, solver);
                    solver
                };
            }
            for step in steps {
                self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
                step.items().unwrap_or_default().iter().try_for_each(|command| self.command(command))?;
                self.limit(super::ask::BUILD_STEPS);
                proven &= matches!(self.check(), Answer::Proven);
                self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
            }
            if alone {
                // SAFETY: the solver of the steps, not used again.
                unsafe { Z3_solver_dec_ref(self.c, self.solver) };
                self.solver = asked;
            }
            self.within = within;
            self.lemmas.insert(proof.clone(), proven);
        }
        if self.lemmas[&proof] {
            let claim = self.term(claim)?;
            // SAFETY: a term of this context.
            unsafe { Z3_solver_assert(self.c, self.solver, claim) };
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
        if self.lists.contains(&sort) {
            let most = c_string(&length.to_string());
            // SAFETY: a list of this context, held to a number.
            unsafe {
                let most = Z3_mk_numeral(self.c, most.as_ptr(), self.sorts["Int"]);
                self.limits.push(Z3_mk_le(self.c, Z3_mk_seq_length(self.c, term), most));
            }
            return Ok(());
        }
        let Some(data) = self.data.get(&sort).filter(|data| data.constructors.len() == 1 && depth > 0) else {
            return Ok(());
        };
        for accessor in data.fields.values().flatten().copied().collect::<Vec<_>>() {
            let field = self.app(accessor, &[term])?;
            self.shorten(field, length, depth - 1)?;
        }

        Ok(())
    }

    /// Asks `case`, a scope's commands, again in a new scope with each list held to `length` elements. Only a value it
    /// finds counts, and the case's own `pop` closes the scope. None where the case holds no list to shorten, so the
    /// same question is not asked again.
    pub(crate) fn check_within(&mut self, case: &[Term], length: u32) -> Result<Option<Answer>, String> {
        self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
        self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
        self.within = Some(length);
        self.limits.clear();
        let built = case.iter().try_for_each(|command| self.command(command));
        let constants: Vec<Ptr> = self.scopes.last().into_iter().flatten().map(|(_, constant)| *constant).collect();
        let shortened = constants.into_iter().try_for_each(|constant| self.shorten(constant, length, 2));
        self.within = None;
        built.and(shortened)?;
        if self.limits.is_empty() {
            return Ok(None);
        }
        for limit in std::mem::take(&mut self.limits) {
            // SAFETY: a claim of this context.
            unsafe { Z3_solver_assert(self.c, self.solver, limit) };
        }

        Ok(Some(self.check()))
    }

    /// Whether the facts of `case`, the commands of the scope just proven, contradict each other: asked again in a new
    /// scope with the case's claim held the other way round, the solver refuses that too. Such a proof is worth nothing.
    pub(crate) fn contradicts(&mut self, case: &[Term], steps: u32) -> Result<bool, String> {
        let Some((goal, facts)) = case.split_last() else {
            return Ok(false);
        };
        let Some([_, claim]) = goal.items() else {
            return Ok(false);
        };
        let negated = Term::list(vec![Term::atom("not"), claim.clone()]);
        self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
        self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
        self.limits.clear();
        facts.iter().try_for_each(|command| self.command(command))?;
        self.command(&Term::list(vec![Term::atom("assert"), negated]))?;
        self.limit(steps);

        Ok(matches!(self.check(), Answer::Proven))
    }

    /// Values that break the last broken case with each int near 0, and as many of them 0 as can be, or `None` where
    /// none is found: a developer reads a small value faster than the first one the solver met. `case` is the case's
    /// commands. The search ends after `steps` of the solver's own count, with the smallest values found until then.
    pub(crate) fn smaller(&mut self, case: &[Term], steps: u64) -> Result<Option<Answer>, String> {
        self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
        self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
        self.limits.clear();
        case.iter().try_for_each(|command| self.command(command))?;
        let constants: Vec<Ptr> = self.scopes.last().into_iter().flatten().map(|(_, constant)| *constant).collect();
        let (mut ints, mut lists) = (Vec::new(), Vec::new());
        for constant in constants {
            self.leaves(constant, 3, &mut ints, &mut lists)?;
        }
        self.used();
        let mut left = steps;
        for bound in [1, 16, 1024] {
            if left == 0 {
                break;
            }
            // SAFETY: the solver of this context, and claims of its terms.
            unsafe {
                Z3_solver_push(self.c, self.solver);
                let (low, high) = (self.numeral(-bound), self.numeral(bound));
                for &int in &ints {
                    Z3_solver_assert(self.c, self.solver, Z3_mk_le(self.c, low, int));
                    Z3_solver_assert(self.c, self.solver, Z3_mk_le(self.c, int, high));
                }
            }
            let most = self.numeral(3);
            for &list in &lists {
                let length = if self.listed.contains_key(&self.sort_of(list)) {
                    self.list_length(list)?
                } else {
                    // SAFETY: a list of this context.
                    unsafe { Z3_mk_seq_length(self.c, list) }
                };
                // SAFETY: a length and a number of this context.
                unsafe { Z3_solver_assert(self.c, self.solver, Z3_mk_le(self.c, length, most)) };
            }
            let mut found = self.check_of(&mut left);
            if std::env::var_os("SHARP_Z3_DUMP").is_some() {
                let said = match &found {
                    Answer::Proven => "proven".to_owned(),
                    Answer::Broken(values) => format!("broken {}", values.chars().take(160).collect::<String>()),
                    Answer::Unknown(why) => format!("unknown {why}"),
                };
                eprintln!("Z3Q bound {bound} ints {} lists {} {said}", ints.len(), lists.len());
            }
            let broken = matches!(found, Answer::Broken(_));
            let mut zeroed = 0;
            for &int in ints.iter().take(if broken { 16 } else { 0 }) {
                for zero in [true, false] {
                    if left == 0 {
                        break;
                    }
                    // SAFETY: as above.
                    unsafe {
                        Z3_solver_push(self.c, self.solver);
                        let none = self.numeral(0);
                        let held = if zero { Z3_mk_eq(self.c, int, none) } else { Z3_mk_le(self.c, none, int) };
                        Z3_solver_assert(self.c, self.solver, held);
                    }
                    match self.check_of(&mut left) {
                        answer @ Answer::Broken(_) => {
                            found = answer;
                            zeroed += 1;
                            break;
                        }
                        // SAFETY: the scope pushed above.
                        _ => unsafe { Z3_solver_pop(self.c, self.solver, 1) },
                    }
                }
            }
            // SAFETY: each scope pushed above.
            unsafe { Z3_solver_pop(self.c, self.solver, zeroed + 1) };
            if broken {
                return Ok(Some(found));
            }
        }

        Ok(None)
    }

    /// One check of a search that has `left` steps, which the check's own come out of. Z3 reads a limit of 0 as none,
    /// so a search with no step left asks nothing.
    fn check_of(&mut self, left: &mut u64) -> Answer {
        self.limit(u32::try_from(*left).unwrap_or(u32::MAX));
        let answer = self.check();
        *left = left.saturating_sub(self.used());

        answer
    }

    fn numeral(&self, value: i64) -> Ptr {
        let digits = c_string(&value.to_string());
        // SAFETY: a numeral of this context's ints.
        unsafe { Z3_mk_numeral(self.c, digits.as_ptr(), self.sorts["Int"]) }
    }

    /// Each int and each list that `term` is or holds, through at most `depth` fields and the first items of a list.
    fn leaves(&mut self, term: Ptr, depth: usize, ints: &mut Vec<Ptr>, lists: &mut Vec<Ptr>) -> Result<(), String> {
        let sort = self.sort_of(term);
        if sort == self.sorts["Int"] {
            ints.push(term);
            return Ok(());
        }
        if depth == 0 {
            return Ok(());
        }
        if self.listed.contains_key(&sort) {
            lists.push(term);
            let array = self.list_array(term)?;
            for place in 0..3 {
                let place = self.numeral(place);
                // SAFETY: an array of this context and a place in it.
                let item = unsafe { Z3_mk_select(self.c, array, place) };
                let item = self.made(item, "an item")?;
                self.leaves(item, depth - 1, ints, lists)?;
            }
            return Ok(());
        }
        if self.lists.contains(&sort) {
            lists.push(term);
            for place in 0..3 {
                let place = self.numeral(place);
                // SAFETY: a list of this context and a place in it.
                let item = unsafe { Z3_mk_seq_nth(self.c, term, place) };
                let item = self.made(item, "an item")?;
                self.leaves(item, depth - 1, ints, lists)?;
            }
            return Ok(());
        }
        let Some(data) = self.data.get(&sort) else {
            return Ok(());
        };
        // An item of a list, too, is a value of its type and never its base case.
        if let Some((_, held)) = data.constructors.iter().find(|(made, _)| made.ends_with(".none")) {
            let is = self.app(held.tester, &[term])?;
            // SAFETY: a claim of this context.
            unsafe { Z3_solver_assert(self.c, self.solver, Z3_mk_not(self.c, is)) };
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
            self.leaves(field, depth - 1, ints, lists)?;
        }

        Ok(())
    }

    /// Whether the last broken case's values still break it where each method is written out in full for them: its
    /// constants are fixed to those values, and `definitions` are built again as written, so a method that calls itself
    /// is its own definition and not a few calls of it. `case` is the case's commands as written.
    pub(crate) fn confirm(&mut self, definitions: &[Term], case: &[Term]) -> Result<bool, String> {
        let values = std::mem::take(&mut self.values);
        let mut confirmed = false;
        for within in [None, Some(8)] {
            self.command(&Term::list(vec![Term::atom("pop"), Term::atom("1")]))?;
            self.command(&Term::list(vec![Term::atom("push"), Term::atom("1")]))?;
            let globals = self.globals.clone();
            let written = self.written.clone();
            let tied = self.tied.clone();
            self.fulls += 1;
            self.full = self.fulls;
            self.within = within;
            self.limits.clear();
            let built = definitions.iter().chain(case).try_for_each(|command| self.command(command));
            self.within = None;
            self.full = 0;
            let answer = built.map(|()| {
                for (name, value) in &values {
                    if let Some(Global::Constant(constant)) = self.globals.get(name) {
                        // SAFETY: a constant and a value of its sort, both of this context.
                        unsafe {
                            let equal = Z3_mk_eq(self.c, *constant, *value);
                            Z3_solver_assert(self.c, self.solver, equal);
                        }
                    }
                }
                for limit in std::mem::take(&mut self.limits) {
                    // SAFETY: a claim of this context.
                    unsafe { Z3_solver_assert(self.c, self.solver, limit) };
                }
                self.check()
            });
            self.globals = globals;
            self.written = written;
            self.tied = tied;
            match answer? {
                Answer::Broken(_) => confirmed = true,
                Answer::Proven => {}
                Answer::Unknown(_) => continue,
            }
            break;
        }

        Ok(confirmed)
    }

    /// The steps Z3 has counted in this solver's context since it was last asked, the measure its limit is in: read
    /// once after each check.
    pub(crate) fn used(&mut self) -> u64 {
        // Z3 5.5.0 corrupts memory when two threads read statistics at once, each of its own context.
        static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _held = ONE_AT_A_TIME.lock();
        // SAFETY: statistics of this solver, held while this call reads them.
        unsafe {
            let stats = Z3_solver_get_statistics(self.c, self.solver);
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

    /// Ends each check after `steps` of the solver's own count, which no clock or load changes.
    pub(crate) fn limit(&mut self, steps: u32) {
        // SAFETY: parameters of this context, given to its solver and released.
        unsafe {
            let params = Z3_mk_params(self.c);
            Z3_params_inc_ref(self.c, params);
            Z3_params_set_uint(self.c, params, Z3_mk_string_symbol(self.c, c"rlimit".as_ptr()), steps);
            Z3_solver_set_params(self.c, self.solver, params);
            Z3_params_dec_ref(self.c, params);
        }
    }

    /// How many quantifiers, lambdas and unknown products the solver holds, as its own printout counts them.
    pub(crate) fn shape(&self) -> String {
        // SAFETY: the solver of this context.
        let all = text(unsafe { Z3_solver_to_string(self.c, self.solver) });
        let found = |word: &str| all.matches(word).count();

        let mut operations: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for part in all.split("(str.").skip(1) {
            let name: String = part.chars().take_while(|one| one.is_alphanumeric() || "_.+".contains(*one)).collect();
            operations.insert(format!("str.{name}"));
        }
        let strings = all.contains("String");
        let literals = all.contains(" \"") || all.contains("(\"");

        format!(
            "Z=forall:{},exists:{},lambda:{},nl:{} T=string:{}+literal:{}+{}",
            found("(forall"),
            found("(exists"),
            found("(lambda"),
            found("(nl.mul"),
            u8::from(strings),
            u8::from(literals),
            operations.into_iter().collect::<Vec<_>>().join("+")
        )
    }

    pub(crate) fn check(&mut self) -> Answer {
        // SAFETY: the solver of this context, its model while this call reads it.
        unsafe {
            let asked = Z3_solver_check(self.c, self.solver);
            match asked {
                UNSAT => Answer::Proven,
                SAT => {
                    let model = Z3_solver_get_model(self.c, self.solver);
                    if model.is_null() {
                        return Answer::Broken(String::new());
                    }
                    Z3_model_inc_ref(self.c, model);
                    let mut values = Vec::new();
                    self.values.clear();
                    let mut held = Vec::new();
                    for (name, constant) in self.scopes.last().into_iter().flatten() {
                        let mut value = std::ptr::null_mut();
                        if Z3_model_eval(self.c, model, *constant, true, &raw mut value) {
                            let written = text(Z3_ast_to_string(self.c, value)).replace('\n', " ");
                            values.push(format!("{name} = {written}"));
                            held.push((name.clone(), value));
                        }
                    }
                    Z3_model_dec_ref(self.c, model);
                    self.values = held;
                    Answer::Broken(values.join("\n"))
                }
                _ => {
                    let why = text(Z3_solver_get_reason_unknown(self.c, self.solver));
                    Answer::Unknown(why)
                }
            }
        }
    }
}

/// Adds `seconds` under `name` to the profile `SHARP_Z3_PROFILE` names.
pub(crate) fn profiled(name: &str, seconds: f64) {
    let mut table = PROFILE.lock().unwrap();
    let entry = table.entry(name.to_owned()).or_insert((0.0, 0));
    entry.0 += seconds;
    entry.1 += 1;
}

thread_local! {
    static PROFILE_CHILD: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

static PROFILE: std::sync::Mutex<std::collections::BTreeMap<String, (f64, u64)>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

impl Drop for Builder {
    fn drop(&mut self) {
        if let Some(path) = std::env::var_os("SHARP_Z3_PROFILE") {
            let table = PROFILE.lock().unwrap();
            let mut rows: Vec<_> = table.iter().collect();
            rows.sort_by(|a, b| b.1.0.total_cmp(&a.1.0));
            let text: String = rows.iter().take(60).map(|(head, (own, count))| format!("{own:.4} {count} {head}\n")).collect();
            let _ = std::fs::write(path, text);
        }
        // SAFETY: the solver, not used again.
        unsafe { Z3_solver_dec_ref(self.c, self.solver) };
    }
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
fn places<'term>(rows: &'term Term, body: &'term Term) -> Option<(Vec<&'term str>, Vec<Term>)> {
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
