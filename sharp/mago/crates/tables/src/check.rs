//! The one walk over a body's rows.
//!
//! It types every expression, follows the branches, and asks every rule of a node when it stands on it. What it can't type is `Any`, counted with its reason, so no rule fires on it.

mod access;
mod behaviors;
mod comparisons;
mod decided;
mod declared;
mod effects;
mod entity;
mod externs;
mod fixed;
mod generics;
mod hosts;
mod imported;
mod inherit;
mod initialization;
mod json;
mod laws;
pub mod load;
mod locals;
mod machines;
mod matches;
mod mcp;
mod modules;
mod owned;
mod parallel;
mod php;
mod plain_uses;
mod query;
mod ranges;
mod readonly;
mod routes;
pub mod rules;
mod shape;
mod spelled;
mod stored;
mod test_rules;
mod tested;
mod uses;
mod values;
mod variance;
mod wide;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::BARE_ROOT_CLASSES;
use mago_names::HOST_EXCEPTIONS;
use std::collections::BTreeMap;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::ttype::union::TUnion;
use mago_syntax::cst::NodeKind;
use mago_word::Word;

use crate::Name;
use crate::Place;
use crate::Tables;
use crate::declarations::At;
use crate::declarations::Declarations;
use crate::declarations::Member;
use crate::declarations::Sort;
use crate::declarations::child;
use crate::declarations::children;
use crate::declarations::kind;
use crate::declarations::name;
use crate::types::ANY;
use crate::types::BOOL;
use crate::types::FALSE;
use crate::types::FLOAT;
use crate::types::INT;
use crate::types::MIXED;
use crate::types::NEVER;
use crate::types::NULL;
use crate::types::OBJECT;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TRUE;
use crate::types::TypeId;
use crate::types::Types;
use crate::types::VOID;

pub struct Found {
    pub file: u32,
    pub row: u32,
    pub code: &'static str,
    /// Whether it stands where the node ends, and not where it starts.
    pub closing: bool,
    /// The two types that did not fit, or the member that was called.
    pub note: Box<str>,
}

/// The member the call or access at `row` runs, read from a value of the type `of`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    pub row: u32,
    pub member: u32,
    pub of: TypeId,
}

/// What compiling and law proving read of one file.
#[derive(Default)]
pub struct Answers {
    /// The type of each expression, written type and local declared without one, by row.
    pub types: Vec<TypeId>,
    /// The member each call, `new` and member access runs, in the order of the rows.
    pub targets: Vec<Target>,
    /// The type arguments each generic call takes, one per parameter in declaration order, by the row of the call.
    /// A `new` takes those of the type it answers.
    pub type_arguments: Vec<(u32, Box<[TypeId]>)>,
    /// The type each runtime test reads, by the row of the type it writes, or of a list pattern.
    pub tested: Vec<(u32, TypeId)>,
    /// The rows of the tests of `List<Any?>` on a value that is a `List` or null, which ask only whether it is null.
    pub only_null: Vec<u32>,
    /// The classes a type parameter written as a class, as in `TItem.make()`, can be, by the row of its name.
    pub bounds: Vec<(u32, Box<[u32]>)>,
}

/// The class table of the whole run, which every file's answers name members and types of.
pub struct Classes<'run> {
    pub tables: &'run Tables,
    pub declarations: &'run Declarations,
    pub types: &'run Types,
    /// The effects each `uses` a function type writes lists, by its key.
    pub uses: &'run [Vec<u32>],
}

/// Compiles one file, from its answers.
pub type Compile<'run> = dyn FnMut(u32, Answers, &Classes<'_>) + 'run;

pub struct Report {
    pub bodies: usize,
    /// The bodies the rules walked, which nothing else walks.
    pub walked: usize,
    pub expressions: usize,
    pub unknown: usize,
    pub types: usize,
    pub found: Vec<Found>,
    pub why: BTreeMap<&'static str, usize>,
    /// Each is a `duplicate-definition` error, in a file the tables hold no rows of.
    pub repeats: Vec<Repeat>,
}

/// A plain PHP class-like that takes the name of a PHP# one.
pub struct Repeat {
    pub path: Box<[u8]>,
    pub offset: u32,
}

impl Report {
    /// Whether the build is refused.
    #[must_use]
    pub fn refuses(&self) -> bool {
        !self.repeats.is_empty() || !self.found.is_empty()
    }
}

/// What one condition says about one local, or that it says it of no other.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Atom {
    local: u32,
    test: u64,
    holds: bool,
}

#[derive(Clone)]
struct Locals {
    types: Vec<TypeId>,
    /// Whether each local holds a text the code fixes, or a list of them.
    fixed: Vec<u8>,
    /// Whether the `Async` each local holds was awaited.
    ran: Vec<bool>,
    /// The values each `int` local can hold, by the comparisons above.
    ranges: Vec<ranges::Range>,
    dead: bool,
}

struct Local {
    name: Name,
    declared: TypeId,
    /// Set for a `let` local.
    kept: Option<locals::Kept>,
    /// Where the value it holds came from.
    origin: owned::Origin,
    /// The value it was declared with.
    from: Option<At>,
    /// Why it never changes, where it doesn't.
    fixed: Option<locals::Fixed>,
    /// The value that gave it an `Async`, until something reads it.
    unrun: Option<At>,
    /// The value the pattern that bound it tested.
    tested: Option<At>,
    /// Whether its value is one a name nothing declares gives.
    unknown: bool,
    /// Whether it holds a read of a key that may be missing, so a test of it against `null` says something.
    absent: bool,
}

/// The namespace of the engine's own functions.
const ENGINE: &[u8] = b"Sharp\\Internal";

/// The substitution of the type parameters of one call.
type Given = Vec<(TypeId, TypeId)>;

struct Checker<'tables> {
    /// The plain PHP classes of the app, by their names in lower case.
    /// The answers of the files not yet handed to compiling.
    /// The methods whose bodies the rules walked, by their files and rows.
    walked: HashSet<(u32, u32)>,
    answers: HashMap<u32, Answers>,
    handed: HashSet<u32>,
    app_plain: HashSet<Vec<u8>>,
    /// Whether the statements checked are those of a law's body.
    in_law: bool,
    /// The row of each name a pattern compares with, which it reads as a type.
    compared_names: Vec<(u32, u32)>,
    /// Whether the body being checked is `async`, so it may `await`.
    waits: bool,
    /// Whether each local is read by its declared type alone, see [`decided`].
    declared_read: bool,
    /// The condition of the `if` or loop being read.
    condition_at: Option<At>,
    /// The type parameters that calls still open have written arguments for.
    written_arguments: Vec<TypeId>,
    /// The type parameters of the call being read that an argument has fixed, as a type argument of a class that
    /// stays what it is.
    fixed_arguments: Vec<TypeId>,
    /// Whether an argument is being learned from, which fixes what a type that stays holds.
    exact: bool,
    /// The plain PHP functions and methods whose result a caller must use.
    must_use: Vec<u32>,
    /// Whether the body is one that runs on no object: a static method's or a law's.
    no_this: bool,
    /// Whether the method's body yields, so what it returns reaches no caller.
    generator: bool,
    /// Whether a written type argument's bound is being read.
    bounding: bool,
    /// The built-ins, and each plain PHP class and function taken in so far.
    prelude: CodebaseMetadata,
    plain: &'tables dyn load::Plain,
    /// The `extern` line that states the signature of each member, by its class and name in lowercase.
    stated: mago_hash::HashMap<(Vec<u8>, Vec<u8>), At>,
    /// Each class and member a line declares, in lowercase.
    lined: mago_hash::HashSet<(Vec<u8>, Vec<u8>)>,
    /// The class and name a line declares each member of plain PHP by.
    needs: mago_hash::HashMap<u32, (Vec<u8>, Vec<u8>)>,
    /// The plain PHP classes looked for.
    tried: mago_hash::HashSet<Vec<u8>>,
    functions_loaded: bool,
    modules: modules::Modules,
    /// The classes taken from the prelude, by their name there.
    outside: HashMap<u32, Word>,
    /// The names of each named tuple type's elements.
    tuples: Vec<Vec<Name>>,
    /// The calls of `parallel()` being walked, and those walked.
    sites_open: Vec<parallel::Site>,
    sites: Vec<parallel::Site>,
    /// The prelude's constants, decoded when code first reads one.
    constants: Option<HashMap<Word, TUnion>>,
    /// What a parameter left out of a call stands for.
    defaults: HashMap<(u32, u32), TypeId>,
    tables: &'tables mut Tables,
    declarations: Declarations,
    types: Types,
    fits: HashMap<(TypeId, TypeId), bool>,
    short: HashMap<Name, Name>,
    locals: Vec<Local>,
    now: Locals,
    /// Each use of a private member.
    uses: Vec<access::Use>,
    /// How many lambdas are around the current row.
    lambdas: u32,
    /// The row of a call that is a statement of its own.
    alone: Option<At>,
    /// The type arguments of the value whose method the arguments being checked go to.
    rigid: Vec<TypeId>,
    /// Whether the arguments being checked go to a plain function or method.
    plain_arguments: bool,
    /// The row of the last pattern that no value it tests matches.
    never: Option<At>,
    /// Whether the arguments of the call being checked hold what a missing name gives.
    learned_lost: bool,
    /// The last read of a map refused for its key.
    absent: Option<At>,
    /// The last comparison of a member nothing declares with a case, whose `else` today's check takes to be dead.
    dead_else: Option<At>,
    /// The row of the last use of a name nothing declares.
    missed: Option<At>,
    /// Whether the assignment being checked reads what it writes, as `+=` does.
    compound: bool,
    /// Groups of locals of which at least one isn't `null`, as `a?.x ?? b?.x ?? throw` says.
    either: Vec<Vec<usize>>,
    /// What every condition above the current row is known to say.
    known: Vec<Atom>,
    /// The `||` conditions above, of each of which one side holds. `known` marks where each was learned.
    disjunctions: Vec<Vec<Atom>>,
    breaks: Vec<Option<Locals>>,
    class: u32,
    member: u32,
    this: TypeId,
    returns: TypeId,
    lambda: Option<TypeId>,
    /// Who uses each class and member.
    reached: wide::Reached,
    /// Each namespace an `extern namespace` line gives, in lowercase, with the folder it gives it to.
    renamed: Vec<(Vec<u8>, Vec<u8>)>,
    /// Whether the value being typed is one a pattern tests another against.
    testing: bool,
    /// The target an assignment writes, and the read `??` guards.
    writing: Option<At>,
    quiet: Option<At>,
    /// The last member a `?.` chain left that is never null itself.
    shortened: Option<At>,
    report: Report,
    /// The rows of the method being checked whose value is a `Routes`.
    routes: Vec<u32>,
    effects: effects::Effects,
    values: values::Values,
    /// Each member reached while this is kept.
    noted: Option<Vec<u32>>,
    /// Whether the last write was of a static property.
    wrote_static: bool,
}

/// Checks every body of the program.
///
/// # Panics
///
/// Panics when the prelude this binary embeds does not decode.
pub fn check(tables: &mut Tables, plain: &dyn load::Plain, compile: &mut Compile<'_>) -> Report {
    run(tables, plain, None, compile)
}

/// Hands `compile` the answers of the files `wanted` marks, by their numbers, as [`check`] does, and checks no other
/// file's bodies and reports nothing.
pub fn answers(tables: &mut Tables, plain: &dyn load::Plain, wanted: &[bool], compile: &mut Compile<'_>) {
    run(tables, plain, Some(wanted), compile);
}

#[expect(clippy::expect_used, reason = "the build encodes the bytes this reads")]
fn run(tables: &mut Tables, plain: &dyn load::Plain, wanted: Option<&[bool]>, compile: &mut Compile<'_>) -> Report {
    let skipped = |file: u32| wanted.is_some_and(|wanted| !wanted[file as usize]);
    let declarations = Declarations::collect(tables);
    // The class-likes and the functions alone: nothing here reads the rest of the prelude.
    let prelude: CodebaseMetadata =
        mago_codex::metadata::decode_part(mago_prelude::ENCODED_ENTRIES).expect("the embedded entries decode");
    let mut checker = Checker {
        prelude,
        plain,
        tried: mago_hash::HashSet::default(),
        functions_loaded: false,
        modules: modules::Modules::default(),
        stated: mago_hash::HashMap::default(),
        lined: mago_hash::HashSet::default(),
        needs: mago_hash::HashMap::default(),
        outside: HashMap::default(),
        tuples: Vec::new(),
        sites_open: Vec::new(),
        sites: Vec::new(),
        constants: None,
        defaults: HashMap::default(),
        tables,
        declarations,
        types: Types::default(),
        fits: HashMap::default(),
        short: HashMap::default(),
        locals: Vec::new(),
        waits: false,
        now: Locals { types: Vec::new(), fixed: Vec::new(), ranges: Vec::new(), ran: Vec::new(), dead: false },
        uses: Vec::new(),
        lambdas: 0,
        condition_at: None,
        written_arguments: Vec::new(),
        fixed_arguments: Vec::new(),
        exact: false,
        must_use: Vec::new(),
        no_this: false,
        generator: false,
        bounding: false,
        declared_read: false,
        alone: None,
        plain_arguments: false,
        rigid: Vec::new(),
        missed: None,
        never: None,
        dead_else: None,
        absent: None,
        learned_lost: false,
        compound: false,
        either: Vec::new(),
        known: Vec::new(),
        disjunctions: Vec::new(),
        breaks: Vec::new(),
        class: 0,
        member: 0,
        this: ANY,
        returns: VOID,
        lambda: None,
        writing: None,
        quiet: None,
        shortened: None,
        routes: Vec::new(),
        effects: effects::Effects::default(),
        values: values::Values::default(),
        noted: None,
        wrote_static: false,
        testing: false,
        reached: wide::Reached::default(),
        renamed: Vec::new(),
        compared_names: Vec::new(),
        in_law: false,
        app_plain: HashSet::default(),
        answers: HashMap::default(),
        walked: HashSet::default(),
        handed: HashSet::default(),
        report: Report {
            bodies: 0,
            walked: 0,
            expressions: 0,
            unknown: 0,
            types: 0,
            found: Vec::new(),
            why: BTreeMap::new(),
            repeats: Vec::new(),
        },
    };
    for at in std::mem::take(&mut checker.declarations.repeated) {
        checker.found("duplicate-definition", at);
    }
    checker.repeats_outside();
    checker.record_reaches();
    checker.root_namespaces();
    checker.externs();
    checker.stated_signatures();
    // The walk takes the classes the project declares: a pass may load more of the prelude's.
    let declared = checker.declarations.classes.len() as u32;
    // These type expressions of their own, so they run before the walk hands any file over.
    // A file's answers are held until its last class is checked.
    let mut last = HashMap::default();
    for class in 1..declared {
        last.insert(checker.declarations.classes[class as usize].at.file, class);
    }
    // Before the walk, which goes up each header until it ends.
    checker.cycles();
    // Before the walk, which passes over each body the rules take.
    if wanted.is_none() {
        checker.written_rules();
    }
    for class in 1..declared {
        let file = checker.declarations.classes[class as usize].at.file;
        if skipped(file) {
            continue;
        }
        checker.class(class);
        if last.get(&file) == Some(&class) {
            checker.declared_values(file);
            checker.hand(file, compile);
        }
    }
    // What follows only reports, but for the files with no class.
    if wanted.is_some() {
        for file in 0..checker.tables.files.len() as u32 {
            if !skipped(file) && !checker.handed.contains(&file) {
                checker.declared_values(file);
                checker.hand(file, compile);
            }
        }

        return checker.report;
    }
    // These come after the walk, which takes the classes that are declared and none of the prelude's.
    checker.reserved_namespaces();
    checker.route_paths();
    checker.mcp_tools();
    checker.extern_properties();
    checker.written_type_arguments();
    checker.inheritance();
    checker.use_rules();
    checker.modules();
    checker.imports();
    checker.effect_declarations();
    checker.unused_members();
    checker.uninitialized_properties();
    checker.variances();
    checker.behaviors();
    checker.machines();
    checker.check_runs_app();
    checker.refuse_effects();
    // A name a pattern compares with is no type it fails to find.
    let compared = std::mem::take(&mut checker.compared_names);
    checker
        .report
        .found
        .retain(|one| one.code != "non-existent-class-like" || !compared.contains(&(one.file, one.row)));
    checker.project_shape();
    checker.extern_lines();
    checker.readonly_declarations();
    checker.field_attributes();
    checker.family_keys();
    // The files with no class are typed and handed over here.
    for file in 0..checker.tables.files.len() as u32 {
        if !checker.handed.contains(&file) {
            checker.declared_values(file);
            checker.hand(file, compile);
        }
    }
    checker.report.types = checker.types.all.len();

    checker.report
}

/// Whether PHP# code writes the root class `name` without an import: the few every file names, and PHP's exception
/// names, which have their own error, spec section 23.
fn bare_root(name: &[u8]) -> bool {
    BARE_ROOT_CLASSES.iter().any(|class| class.as_bytes().eq_ignore_ascii_case(name))
        || HOST_EXCEPTIONS.iter().any(|(class, _)| class.as_bytes().eq_ignore_ascii_case(name))
}

impl Checker<'_> {
    fn text(&self, name: Name) -> &[u8] {
        self.tables.names.text(name)
    }

    /// The last part of a resolved name, which is what the source writes of a local or a function.
    fn short_name(&mut self, full: Name) -> Name {
        if let Some(&short) = self.short.get(&full) {
            return short;
        }
        let text = self.tables.names.text(full);
        let short = match text.iter().rposition(|&byte| byte == b'\\') {
            Some(at) => {
                let part = text[at + 1..].to_vec();
                self.tables.names.intern(&part)
            }
            None => full,
        };
        self.short.insert(full, short);

        short
    }

    /// Reports what reads `of` though it may hold `null`, or holds nothing else.
    fn nullable(&mut self, of: TypeId, at: At, possibly: &'static str, always: &'static str) {
        // What reads an `Any?` is refused as what reads an `Any` is.
        if self.untyped(of) {
            return;
        }
        if of == NULL {
            self.found(always, at);
        } else if self.types.holds(of, NULL) {
            self.found(possibly, at);
        }
    }

    fn unknown(&mut self, why: &'static str) -> TypeId {
        self.report.unknown += 1;
        *self.report.why.entry(why).or_insert(0) += 1;

        ANY
    }

    /// Reports `code` at `at`, unless it stands there already.
    fn found_once(&mut self, code: &'static str, at: At) {
        if !self.report.found.iter().any(|one| one.file == at.file && one.row == at.row && one.code == code) {
            self.found(code, at);
        }
    }

    /// Refuses `at` once, when no row inside it or around it is refused so already.
    fn found_over(&mut self, code: &'static str, at: At) {
        let inside =
            |outer: u32, row: u32| outer <= row && row < self.tables.files[at.file as usize][outer as usize].end;
        let found =
            self.report.found.iter().any(|one| {
                one.file == at.file && one.code == code && (inside(at.row, one.row) || inside(one.row, at.row))
            });
        if !found {
            self.found(code, at);
        }
    }

    fn found(&mut self, code: &'static str, at: At) {
        self.report.found.push(Found { file: at.file, row: at.row, code, closing: false, note: Box::default() });
    }

    fn unwrapped(&self, mut at: At) -> At {
        while self.kind(at) == NodeKind::Parenthesized
            && let Some(&inner) = self.parts(at).first()
        {
            at = inner;
        }

        at
    }

    fn parts(&self, at: At) -> Vec<At> {
        children(self.tables, at).collect()
    }

    fn kind(&self, at: At) -> NodeKind {
        kind(self.tables, at)
    }

    fn name(&self, at: At) -> Name {
        name(self.tables, at)
    }

    fn child(&self, at: At, wanted: NodeKind) -> Option<At> {
        child(self.tables, at, wanted)
    }

    /// The class `called` names in the file of the row `at`: as resolved, as imported there, or of `Sharp`.
    fn class_named(&mut self, called: Name, at: At) -> Option<u32> {
        let short = self.short_name(called);
        // What the file imports under another name keeps its own, which the file may also import as a short name.
        let aliased = self.declarations.imported.iter().any(|&(item, full)| {
            item.file == at.file && full == called && self.child(item, NodeKind::UseItemAlias).is_some()
        });
        let resolved = self.kind(at) == NodeKind::Identifier || short != called || aliased;
        let imported = self.declarations.imports.get(&(at.file, short)).copied();
        let prelude = [b"Sharp\\", self.tables.names.text(short)].concat();
        let prelude = self.tables.names.intern(&prelude);
        // A file reaches a class of its own namespace by its short name.
        let near = self.declarations.namespaces.get(&at.file).copied().map(|namespace| {
            let full = [self.tables.names.text(namespace), b"\\", self.tables.names.text(short)].concat();

            self.tables.names.intern(&full)
        });
        // A resolved name says which class it is, and what a file imports under a short name comes before the rest.
        let order = match imported {
            Some(full) if !resolved => [Some(full), None, None, None],
            Some(full) => [Some(called), Some(full), None, None],
            None => [Some(called), near.filter(|_| !resolved), Some(prelude), Some(short)],
        };
        let mut hid = false;
        for one in order.into_iter().flatten() {
            // A file of a namespace reaches no root class by its short name without importing it.
            if one == short
                && imported.is_none()
                && near.is_some_and(|near| near != short)
                && !self.library(at.file)
                && !bare_root(self.tables.names.text(short))
            {
                hid |= self.outside_class(one).is_some() || self.declarations.by_name.contains_key(&one);
                continue;
            }
            if !self.renamed.is_empty() && !self.library(at.file) {
                let written = self.tables.names.text(one).to_vec();
                if let Some(root) = self.root_name(&written) {
                    let root = self.tables.names.intern(&root);
                    return self.outside_class(root);
                }
                if self.hidden(&written) {
                    hid = true;
                    continue;
                }
            }
            if let Some(&class) = self.declarations.by_name.get(&one) {
                self.uses_test_code(class, at);

                return Some(class);
            }
            if let Some(class) = self.outside_class(one) {
                return Some(class);
            }
        }
        // The name is a library's, which code reaches through the namespace its line gives.
        if hid {
            self.found_over("non-existent-class-like", at);
        }

        None
    }

    /// The type a `Hint` row, or any row of a hint, writes, seen from `class` and `member`.
    /// The type the type written at `at` names, inside `class` and `member`, which its row answers.
    fn hint(&mut self, at: At, class: u32, member: u32) -> TypeId {
        let named = self.named_by(at, class, member);
        if (at.file as usize) < self.tables.files.len() {
            self.answer(at, named);
        }

        named
    }

    fn named_by(&mut self, at: At, class: u32, member: u32) -> TypeId {
        match self.kind(at) {
            NodeKind::Hint | NodeKind::ParenthesizedHint | NodeKind::TupleElementHint => match self.parts(at).first() {
                Some(&inner) => self.hint(inner, class, member),
                None => ANY,
            },
            NodeKind::NullableHint => {
                let inner = self.parts(at).first().map_or(ANY, |&inner| self.hint(inner, class, member));

                self.types.unite(inner, NULL)
            }
            NodeKind::IntersectionHint => {
                let all: Vec<TypeId> = self.parts(at).iter().map(|&one| self.hint(one, class, member)).collect();

                self.types.intersection(&all)
            }
            NodeKind::UnionHint => {
                let mut all = NEVER;
                for one in self.parts(at) {
                    let one = self.hint(one, class, member);
                    all = self.types.unite(all, one);
                }

                all
            }
            NodeKind::TupleHint => {
                let all: Vec<TypeId> = self.parts(at).iter().map(|&one| self.hint(one, class, member)).collect();

                let named: Vec<Name> = self
                    .parts(at)
                    .iter()
                    .map(|&one| self.child(one, NodeKind::LocalIdentifier).map_or(0, |named| self.name(named)))
                    .collect();
                // A tuple's key is where its elements' names are, one past it, and 0 when none has a name.
                let mut key = 0;
                if named.iter().any(|&one| one != 0) {
                    let place = self.tuples.iter().position(|one| *one == named).unwrap_or_else(|| {
                        self.tuples.push(named);
                        self.tuples.len() - 1
                    });
                    key = place as u32 + 1;
                }

                self.types.make(Shape::Tuple, key, &all)
            }
            // What it returns is written first, as in `Function<R(T)>`.
            NodeKind::FunctionHint => {
                let mut all = Vec::new();
                let mut uses = None;
                for one in self.parts(at) {
                    match self.kind(one) {
                        NodeKind::Hint => {
                            let part = self.hint(one, class, member);
                            // The first is what it returns, and each later one a parameter.
                            all.push(if all.is_empty() { part } else { self.taking(part) });
                        }
                        NodeKind::Uses => uses = Some(one),
                        _ => {}
                    }
                }
                let key = self.function_cap(uses);

                self.types.make(Shape::Function, key, &all)
            }
            NodeKind::ReadonlyHint => {
                let inner = self.parts(at).last().map_or(ANY, |&inner| self.hint(inner, class, member));

                self.freeze(inner)
            }
            NodeKind::GenericHint => {
                let parts = self.parts(at);
                let called = parts.first().map_or(0, |&one| self.name(one));
                let given: Vec<TypeId> = parts
                    .get(1)
                    .map(|&list| self.parts(list))
                    .unwrap_or_default()
                    .iter()
                    .map(|&one| self.hint(one, class, member))
                    .collect();
                self.named(called, &given, at, class, member)
            }
            NodeKind::LocalIdentifier | NodeKind::Identifier => {
                let called = self.name(at);
                self.named(called, &[], at, class, member)
            }
            _ => ANY,
        }
    }

    fn named(&mut self, called: Name, given: &[TypeId], at: At, class: u32, member: u32) -> TypeId {
        let short = self.short_name(called);
        match self.text(short) {
            b"int" => return INT,
            b"string" => return TEXT,
            b"bool" => return BOOL,
            b"float" => return FLOAT,
            b"void" => return VOID,
            b"never" => return NEVER,
            b"null" => return NULL,
            b"mixed" => return MIXED,
            b"array" | b"iterable" | b"callable" => return ANY,
            b"false" | b"true" => return BOOL,
            b"object" => return OBJECT,
            b"self" | b"static" => return self.instance(class),
            b"Any" => return MIXED,
            b"Object" => return OBJECT,
            b"Self" => return self.instance(class),
            b"List" => return self.types.make(Shape::List, 0, given),
            b"Map" => return self.types.make(Shape::Map, 0, given),
            b"Set" => return self.types.make(Shape::Set, 0, given),
            b"Iterable" => return self.types.make(Shape::Iterable, 0, given),
            b"Function" => return given.first().copied().unwrap_or(ANY),
            _ => {}
        }
        let parameter = self.declarations.members.get(member as usize).and_then(|owner| {
            owner.type_parameters().iter().position(|one| one.0 == short).map(|at| (member, at as u32))
        });
        if let Some((owner, at)) = parameter {
            return self.types.make(Shape::Parameter, (owner << 8) | at, &[]);
        }
        if let Some(at) = self.declarations.classes[class as usize].parameters.iter().position(|one| one.0 == short) {
            return self.types.make(Shape::Parameter, 0x8000_0000 | (class << 8) | at as u32, &[]);
        }
        match self.class_named(called, at) {
            Some(found) => {
                self.hinted_bounds(found, given, at);

                self.types.make(Shape::Class, found, given)
            }
            None => {
                self.undeclared(at);

                self.unknown("a class the sources do not declare")
            }
        }
    }

    /// Refuses the name at `at`, which the project's own code writes and no source declares.
    fn undeclared(&mut self, at: At) {
        if (at.file as usize) >= self.tables.files.len() || self.library(at.file) {
            return;
        }
        let written = self.text(self.name(at));
        // The standard library's namespaces are reached by their own names.
        if !written.split(|&one| one == b'\\').any(|part| part == b"Sharp" || part == b"Internal") {
            self.found_over("non-existent-class-like", at);
        }
    }

    /// The type `typeof(…)` at `at` names.
    fn type_of(&mut self, at: At) -> TypeId {
        self.child(at, NodeKind::Hint).map_or(ANY, |hint| self.typeof_test(hint))
    }

    /// The member `called` of the class value `typeof(of)`, which the class itself does not declare.
    fn class_value(&mut self, before: At, of: TypeId, called: Name) -> Option<(u32, Given)> {
        if self.kind(before) != NodeKind::TypeOf {
            return None;
        }
        let class = self.prelude(b"Sharp\\Class")?;
        let value = self.types.make(Shape::Class, class, &[of]);

        self.find(value, called)
    }

    fn prelude(&mut self, full: &[u8]) -> Option<u32> {
        let called = self.tables.names.intern(full);

        self.declarations.by_name.get(&called).copied().or_else(|| self.outside_class(called))
    }

    /// `of` with each `Async<T>` in it as its `T`.
    fn run(&mut self, of: TypeId) -> TypeId {
        match self.prelude(b"Sharp\\Async") {
            Some(promise) => self.awaited(of, promise),
            None => of,
        }
    }

    /// Why `value` doesn't go where `wanted` does, when a wait is all that is between them.
    fn unawaited(&mut self, value: TypeId, wanted: TypeId) -> Option<&'static str> {
        if self.types.shape(value) == Shape::Function && self.types.shape(wanted) == Shape::Function {
            let [given, asked] = [value, wanted].map(|one| self.types.argument(one, 0));

            return (self.run(given) != given && self.run(asked) == asked).then_some("await-outside-async");
        }
        let done = self.run(value);

        (done != value && self.fits(done, wanted)).then_some("async-needs-await")
    }

    /// The value of `of` where one is needed, which an `Async` isn't until it is awaited.
    fn needed(&mut self, of: TypeId, at: At) -> TypeId {
        let done = self.run(of);
        if done != of {
            self.found_once("async-needs-await", at);
        }

        done
    }

    fn awaited(&mut self, of: TypeId, promise: u32) -> TypeId {
        let made = &self.types.all[of as usize];
        match made.shape {
            Shape::Class if made.key == promise => self.types.argument(of, 0),
            Shape::Union => {
                let all = made.arguments.clone();

                all.iter().fold(NEVER, |sum, &one| {
                    let one = self.awaited(one, promise);
                    self.types.unite(sum, one)
                })
            }
            _ => of,
        }
    }

    /// Whether a class has one above it that the sources do not declare, whose members nothing here names.
    fn open(&mut self, class: u32) -> bool {
        if self.declarations.classes[class as usize].at.file as usize >= self.tables.files.len() {
            return self.outside_is_open(class);
        }
        let above = self.declarations.classes[class as usize].above.clone();

        above.into_iter().any(|hint| {
            let above = self.hint(hint, class, u32::MAX);
            let made = &self.types.all[above as usize];
            if made.shape == Shape::Iterable {
                return false;
            }

            made.shape != Shape::Class || {
                let key = made.key;
                // A plain class's magic methods reach no member a PHP# class below it doesn't declare.
                !self.outside.contains_key(&key) && self.open(key)
            }
        })
    }

    /// `class` as its own members see it.
    fn instance(&mut self, class: u32) -> TypeId {
        let count = self.declarations.classes[class as usize].parameters.len() as u32;
        let own: Vec<TypeId> =
            (0..count).map(|at| self.types.make(Shape::Parameter, 0x8000_0000 | (class << 8) | at, &[])).collect();

        self.types.make(Shape::Class, class, &own)
    }

    fn value_of(&mut self, member: u32) -> TypeId {
        if let Some(value) = self.declarations.members[member as usize].value {
            return value;
        }
        let Member { hint, class, sort, .. } = self.declarations.members[member as usize];
        let value = match (hint, sort) {
            (Some(hint), _) => self.hint(hint, class, member),
            (None, Sort::Method) => VOID,
            (None, Sort::Case) => {
                let held = self.case_class(class, member).unwrap_or(class);

                self.instance(held)
            }
            (None, _) => ANY,
        };
        self.declarations.members[member as usize].value = Some(value);

        value
    }

    fn parameter_of(&mut self, member: u32, at: usize) -> TypeId {
        if let Some(taken) = self.declarations.members[member as usize].parameters[at].taken {
            return taken;
        }
        let owner = &self.declarations.members[member as usize];
        let (hint, class) = (owner.parameters[at].hint, owner.class);
        let variadic = owner.parameters[at].variadic;
        let mut taken = hint.map_or(ANY, |hint| self.hint(hint, class, member));
        taken = self.taking(taken);
        if variadic {
            taken = self.types.make(Shape::List, 0, &[taken]);
        }
        self.declarations.members[member as usize].parameters[at].taken = Some(taken);

        taken
    }

    /// The type `one` of the hints above `of`'s class is, with `of`'s own type arguments.
    fn above(&mut self, of: TypeId) -> Vec<TypeId> {
        let class = self.types.all[of as usize].key;
        let mut given = Given::new();
        self.own(of, &mut given);
        let hints = self.declarations.classes[class as usize].above.clone();

        hints
            .into_iter()
            .map(|hint| {
                let above = self.hint(hint, class, u32::MAX);
                self.apply(above, &given)
            })
            .collect()
    }

    fn own(&mut self, of: TypeId, given: &mut Given) {
        if self.types.shape(of) != Shape::Class {
            return;
        }
        let class = self.types.all[of as usize].key;
        let arguments = self.types.all[of as usize].arguments.clone();
        for (at, &argument) in arguments.iter().enumerate() {
            let parameter = self.types.make(Shape::Parameter, 0x8000_0000 | (class << 8) | at as u32, &[]);
            given.push((parameter, argument));
        }
    }

    fn apply(&mut self, of: TypeId, given: &Given) -> TypeId {
        if given.is_empty() {
            return of;
        }
        let made = &self.types.all[of as usize];
        if made.readonly && matches!(made.shape, Shape::Class | Shape::Object | Shape::Parameter) {
            let (shape, key, arguments) = (made.shape, made.key, made.arguments.clone());
            let writable = self.types.make(shape, key, &arguments);
            let applied = self.apply(writable, given);

            return self.freeze(applied);
        }
        let shape = self.types.shape(of);
        if shape == Shape::Parameter || shape == Shape::Variable {
            return given.iter().find(|one| one.0 == of).map_or(of, |one| one.1);
        }
        let arguments = self.types.all[of as usize].arguments.clone();
        if arguments.is_empty() {
            return of;
        }
        let applied: Vec<TypeId> = arguments.iter().map(|&one| self.apply(one, given)).collect();
        if shape == Shape::Conditional {
            let negated = self.types.all[of as usize].key == 1;

            return self.condition_type(applied[0], applied[1], applied[2], applied[3], negated);
        }
        if applied[..] == arguments[..] {
            return of;
        }
        if shape == Shape::Union {
            return applied.into_iter().fold(NEVER, |all, one| self.types.unite(all, one));
        }
        let key = self.types.all[of as usize].key;

        self.types.make(shape, key, &applied)
    }

    /// Which of `then` and `otherwise` a tested value of `subject` gives.
    fn condition_type(
        &mut self,
        subject: TypeId,
        target: TypeId,
        then: TypeId,
        otherwise: TypeId,
        negated: bool,
    ) -> TypeId {
        let shape = self.types.shape(subject);
        if shape == Shape::Union {
            let all = self.types.all[subject as usize].arguments.clone();

            return all.iter().fold(NEVER, |sum, &one| {
                let one = self.condition_type(one, target, then, otherwise, negated);
                self.types.unite(sum, one)
            });
        }
        // Either, where nothing says which.
        let undecided = matches!(shape, Shape::Any | Shape::Variable | Shape::Parameter)
            || (subject == BOOL && matches!(self.types.shape(target), Shape::Literal));
        if undecided {
            return self.types.unite(then, otherwise);
        }

        if self.fits(subject, target) != negated { then } else { otherwise }
    }

    /// Whether a value of `value` goes where `wanted` is taken.
    fn fits(&mut self, value: TypeId, wanted: TypeId) -> bool {
        let follows = |of: TypeId| matches!(self.types.shape(of), Shape::Conditional | Shape::Variable);
        // What is written `Any` goes only where `Any` does, inside a collection as well.
        let loose = self.types.is_any(value) && value != MIXED;
        if value == wanted || value == NEVER || loose || follows(value) || follows(wanted) {
            return true;
        }
        // A readonly value goes only where `readonly` is written, spec section 13. A union goes member by member.
        let dropped = self.types.all[value as usize].readonly && !self.types.all[wanted as usize].readonly;
        let split = |of: TypeId| self.types.shape(of) == Shape::Union;
        if dropped && !split(value) && !split(wanted) {
            return false;
        }
        if self.types.is_any(wanted) && !dropped {
            return true;
        }
        if let Some(&answer) = self.fits.get(&(value, wanted)) {
            return answer;
        }
        self.fits.insert((value, wanted), true);
        let answer = self.fits_now(value, wanted);
        self.fits.insert((value, wanted), answer);

        answer
    }

    fn fits_now(&mut self, value: TypeId, wanted: TypeId) -> bool {
        let (from, to) = (self.types.shape(value), self.types.shape(wanted));
        // Only a string known to read as a number goes where one is asked.
        if self.types.is_numeric(wanted) && from == Shape::Text && !self.types.is_numeric(value) {
            return false;
        }
        let taken = self.types.all[value as usize].arguments.clone();
        let asked = self.types.all[wanted as usize].arguments.clone();
        if from == Shape::Union {
            return taken.iter().all(|&one| self.fits(one, wanted));
        }
        if to == Shape::Union {
            return asked.iter().any(|&one| self.fits(value, one));
        }
        // A collection or a scalar is no value of a type parameter, which only a value of it is.
        let made = matches!(from, Shape::List | Shape::Map | Shape::Set | Shape::Tuple | Shape::Float | Shape::Literal);
        if from == Shape::Parameter || (to == Shape::Parameter && !made) {
            return true;
        }
        match (from, to) {
            (Shape::Literal, Shape::Bool) => true,
            (Shape::List | Shape::Tuple, Shape::Map) => {
                let key = self.types.argument(wanted, 0);
                let element = self.types.argument(wanted, 1);
                let held = if from == Shape::List { self.types.argument(value, 0) } else { ANY };

                self.fits(INT, key) && self.fits(held, element)
            }
            (Shape::List | Shape::Map | Shape::Set | Shape::Tuple, Shape::Class) => {
                self.is_named(wanted, &[b"Countable", b"Traversable"])
            }
            (Shape::Function, Shape::Class) => self.is_named(wanted, &[b"Closure"]),
            (Shape::Class, Shape::Text) => self.is_named(value, &[b"Sharp\\Bytes", b"Sharp\\Class"]),
            (Shape::Class, Shape::Iterable) if self.outside_iterates(self.types.all[value as usize].key) => true,
            (Shape::Class, Shape::Iterable)
                if self.is_named(value, &[b"Traversable", b"Iterator", b"IteratorAggregate"]) =>
            {
                true
            }
            (Shape::Class, Shape::Object) => true,
            (Shape::Class, Shape::Class | Shape::Iterable) => {
                if from == to && self.types.all[value as usize].key == self.types.all[wanted as usize].key {
                    return self.arguments_fit(self.types.all[value as usize].key, &taken, &asked);
                }
                let (from, to) = (self.types.all[value as usize].key, self.types.all[wanted as usize].key);
                if self.outside_is(from, to) {
                    return true;
                }
                let above = self.above(value);

                above.iter().any(|&one| self.fits(one, wanted))
            }
            (Shape::List | Shape::Set, Shape::Iterable) => {
                let one = self.types.argument(value, 0);
                let other = self.types.argument(wanted, 0);

                self.fits(one, other)
            }
            (Shape::Map, Shape::Iterable) => true,
            // A plain `array<int, T>`, a list whose key is 1, takes a map by number too.
            (Shape::Map, Shape::List) if self.types.all[wanted as usize].key == 1 => {
                let held = [self.types.argument(value, 0), self.types.argument(value, 1)];

                self.fits(held[0], INT) && self.fits(held[1], asked[0])
            }
            (Shape::Tuple, Shape::List | Shape::Iterable) => {
                let one = self.types.argument(wanted, 0);

                taken.iter().all(|&held| self.fits(held, one))
            }
            (Shape::Function, Shape::Function) if asked.is_empty() => true,
            // A function that takes a type parameter takes no scalar, which is not one of it.
            (Shape::Function, Shape::Function) => {
                taken.len() <= asked.len()
                    && taken.iter().zip(asked.iter()).skip(1).all(|(&taken, &asked)| {
                        !(matches!(asked, BOOL | INT | FLOAT | TEXT) && self.types.shape(taken) == Shape::Parameter)
                    })
            }
            // A collection named alone takes one of any elements.
            (Shape::List, Shape::List) | (Shape::Map, Shape::Map) | (Shape::Set, Shape::Set) if asked.is_empty() => {
                true
            }
            _ => {
                from == to && taken.len() == asked.len() && {
                    taken.iter().zip(asked.iter()).all(|(&one, &other)| self.fits(one, other))
                }
            }
        }
    }

    /// Whether the class of `of` is one of `names`.
    fn is_named(&self, of: TypeId, names: &[&[u8]]) -> bool {
        let class = self.types.all[of as usize].key;

        names.contains(&self.text(self.declarations.classes[class as usize].name))
    }

    /// Learns the type arguments of a call from one value.
    fn learn(&mut self, wanted: TypeId, value: TypeId, given: &mut Given) {
        if self.types.is_lost(value) {
            self.learned_lost |= self.types.shape(wanted) == Shape::Parameter;

            return;
        }
        if self.types.shape(wanted) == Shape::Parameter {
            match given.iter().position(|one| one.0 == wanted) {
                // A written type argument says what its parameter is.
                Some(_) if self.written_arguments.contains(&wanted) => {}
                Some(_) if self.fixed_arguments.contains(&wanted) => {}
                // A value's own type parameter stands for itself, which no argument changes.
                Some(at) if self.rigid.contains(&given[at].1) => {}
                Some(at) => given[at].1 = self.types.unite(given[at].1, value),
                None => given.push((wanted, value)),
            }

            return;
        }
        let asked = self.types.all[wanted as usize].arguments.clone();
        if asked.is_empty() {
            return;
        }
        // A value nothing types fixes each type parameter it stands for, so nothing refuses it a second time.
        if self.types.is_any(value) {
            for one in asked {
                self.learn(one, value, given);
            }

            return;
        }
        if self.types.shape(wanted) == Shape::Union {
            let rest = self.types.without(value, NULL);
            for &one in &asked {
                if one != NULL {
                    self.learn(one, rest, given);
                }
            }

            return;
        }
        let taken = self.types.all[value as usize].arguments.clone();
        if self.types.shape(value) == self.types.shape(wanted) || self.types.shape(wanted) == Shape::Iterable {
            // An iterable holds its values before its keys, and a map its keys before its values.
            let mut taken = taken;
            if self.types.shape(wanted) == Shape::Iterable && self.types.shape(value) == Shape::Map {
                taken.reverse();
            }
            let ways = match self.types.shape(wanted) {
                Shape::Class => self.types.all[wanted as usize].key,
                _ => 0,
            };
            for (number, (&one, &other)) in asked.iter().zip(taken.iter()).enumerate() {
                if self.exact && ways != 0 && self.types.shape(one) == Shape::Parameter && self.stays(ways, number) {
                    self.bind_exactly(one, other, given);
                } else {
                    self.learn(one, other, given);
                }
            }
        }
    }

    /// Learns that the type parameter `wanted` is `value` and no wider.
    fn bind_exactly(&mut self, wanted: TypeId, value: TypeId, given: &mut Given) {
        if self.written_arguments.contains(&wanted) || self.fixed_arguments.contains(&wanted) || value == NEVER {
            return self.learn(wanted, value, given);
        }
        match given.iter().position(|one| one.0 == wanted) {
            Some(at) if self.fits(given[at].1, value) => given[at].1 = value,
            Some(at) => given[at].1 = self.types.unite(given[at].1, value),
            None => given.push((wanted, value)),
        }
        self.fixed_arguments.push(wanted);
    }

    /// A type parameter bound to a class or to `Object` has no more members than its bound.
    fn as_bound(&mut self, of: TypeId) -> TypeId {
        if self.types.shape(of) != Shape::Parameter {
            return of;
        }
        match self.bound_of(of) {
            Some(bound) if bound == OBJECT || self.types.shape(bound) == Shape::Class => bound,
            _ => of,
        }
    }

    /// Refuses at `at` to index the union `of` once for each value of it that holds no elements.
    fn index_refused(&mut self, of: TypeId, at: At) -> bool {
        let arms = self.types.all[of as usize].arguments.clone();
        let bad = arms.iter().filter(|&&one| one != NULL && one != FALSE && one != TEXT && self.scalar(one)).count();
        let held =
            |one: TypeId| matches!(self.types.shape(one), Shape::List | Shape::Map | Shape::Tuple | Shape::Class);
        let code =
            if arms.iter().any(|&one| held(one)) { "possibly-invalid-array-access" } else { "invalid-array-access" };
        for _ in 0..bad {
            self.found(code, at);
        }

        bad > 0
    }

    fn take(&mut self, value: TypeId, wanted: TypeId, at: At, code: &'static str, nullable: &'static str) {
        // What is written `Any` says nothing of the value, so it goes only where `Any` does.
        let resource = self.types.is_resource(wanted);
        if self.untyped(value) && (resource || !self.types.is_any(wanted)) && !self.untyped(wanted) {
            let code = match code {
                "invalid-argument" => Some("mixed-argument"),
                "invalid-return-statement" => Some("mixed-return-statement"),
                "invalid-property-assignment-value" => Some("mixed-property-type-coercion"),
                "mismatched-array-index" => Some(code),
                _ => None,
            };
            if let Some(code) = code {
                return self.found(code, at);
            }
        }
        let made = matches!(
            self.types.shape(value),
            Shape::List | Shape::Map | Shape::Set | Shape::Tuple | Shape::Int | Shape::Float | Shape::Text
        );
        if made && self.types.is_resource(wanted) {
            return self.found(code, at);
        }
        // A number written as a string reads as one.
        let written = (value == TEXT && self.kind(at) == NodeKind::LiteralString && self.numeric_text(at))
            .then(|| self.types.numeric());
        let value = written.unwrap_or(value);
        if self.fits(value, wanted) {
            self.holds_functions(value, wanted, at, code);
            return;
        }
        if let Some(code) = self.unawaited(value, wanted) {
            return self.found(code, at);
        }
        let rest = self.types.without(value, NULL);
        let truthy = self.types.without(value, FALSE);
        if value != NULL && self.types.holds(value, NULL) && self.fits(rest, wanted) {
            self.found(nullable, at);
        } else if code == "invalid-argument" && value == NULL {
            self.found("null-argument", at);
        } else if code == "invalid-argument" && value == FALSE {
            self.found("false-argument", at);
        } else if code == "invalid-argument" && self.falsable(value) && self.fits(truthy, wanted) {
            self.found("possibly-false-argument", at);
        } else {
            if code == "invalid-return-statement" && self.falsable(value) && self.fits(truthy, wanted) {
                self.found("falsable-return-statement", at);
            }
            let code = self.refused_as(value, wanted, at, code);
            self.found(code, at);
        }
        let note = format!("{} into {}", self.describe(value), self.describe(wanted));
        if let Some(found) = self.report.found.last_mut() {
            found.note = note.into();
        }
    }

    /// The code for a `value` that doesn't fit `wanted`, which says how near it comes where an argument or a return
    /// takes it.
    fn refused_as(&mut self, value: TypeId, wanted: TypeId, at: At, code: &'static str) -> &'static str {
        let argument = code == "invalid-argument";
        // A dropped `readonly` says nothing of how near the class comes.
        let dropped = self.types.all[value as usize].readonly && !self.types.all[wanted as usize].readonly;
        if dropped || !argument && code != "invalid-return-statement" && code != "invalid-property-assignment-value" {
            return code;
        }
        if argument && self.types.shape(value) == Shape::Union {
            let members = self.types.all[value as usize].arguments.clone();
            if members.iter().any(|&one| self.fits(one, wanted)) {
                return "possibly-invalid-argument";
            }
        }
        // Any string may read as a number.
        let numeric = self.types.numeric();
        if argument && value == TEXT && self.fits(numeric, wanted) {
            return "possibly-invalid-argument";
        }
        // A class above the one a property holds comes near it too.
        let stored = code == "invalid-property-assignment-value";
        // A class above the one asked for, or a map of such classes. A list of them is only refused.
        let [held, asked] = [value, wanted].map(|of| self.types.without(of, NULL));
        // One generic class with other types is another type, and no class above the one asked for.
        let reshaped = self.types.shape(held) == Shape::Class
            && self.types.shape(asked) == Shape::Class
            && self.types.all[held as usize].key == self.types.all[asked as usize].key;
        if reshaped || !matches!(self.types.shape(held), Shape::Class | Shape::Map) || !self.fits(asked, held) {
            return code;
        }
        if stored {
            return "property-type-coercion";
        }
        if !argument {
            return "less-specific-return-statement";
        }
        if held != value && asked == wanted {
            self.found("possibly-null-argument", at);
        }

        "less-specific-argument"
    }

    /// Whether `of` is `Any` as written, with or without `null`.
    fn untyped(&self, of: TypeId) -> bool {
        self.types.holds(of, MIXED)
    }

    /// Whether a value of `of` may be `false` where it holds something else, as plain PHP's failures give it.
    fn falsable(&self, of: TypeId) -> bool {
        of != FALSE && self.types.holds(of, FALSE) && !self.types.holds(of, TRUE)
    }

    /// Reports what reads `of` though it may be `false`, or is nothing else, and gives what it holds otherwise.
    fn unfalse(&mut self, of: TypeId, at: At, possibly: &'static str, always: &'static str) -> TypeId {
        if of == FALSE {
            self.found(always, at);
        } else if self.falsable(of) {
            self.found(possibly, at);

            return self.types.without(of, FALSE);
        }

        of
    }

    fn describe(&self, of: TypeId) -> String {
        let made = &self.types.all[of as usize];
        let mut text = format!("{:?}", made.shape);
        if made.shape == Shape::Class {
            text = String::from_utf8_lossy(self.text(self.declarations.classes[made.key as usize].name)).into_owned();
        }
        if made.shape == Shape::Parameter {
            text = format!("Parameter {:#x}", made.key);
        }
        if !made.arguments.is_empty() {
            let all: Vec<String> = made.arguments.iter().map(|&one| self.describe(one)).collect();
            text = format!("{text}<{}>", all.join(", "));
        }

        text
    }

    // ---- classes and bodies

    fn class(&mut self, class: u32) {
        let at = self.declarations.classes[class as usize].at;
        if self.tables.places.get(at.file as usize) == Some(&Place::Tests) {
            self.test_constructor(class);
        }
        for part in self.parts(at) {
            match self.kind(part) {
                NodeKind::Method | NodeKind::Operator | NodeKind::NamedConstructor => {
                    self.declares_method(class, part);
                    self.judged(false, |checker| checker.method(class, part));
                }
                NodeKind::Property | NodeKind::ClassLikeConstant => {
                    self.judged(false, |checker| checker.initial(class, part));
                }
                NodeKind::Indexer => self.judged(false, |checker| checker.indexer(class, part)),
                NodeKind::Law => self.judged(true, |checker| checker.law(class, part)),
                _ => {}
            }
        }
    }

    fn start(&mut self, class: u32, member: u32) {
        self.class = class;
        self.member = member;
        self.locals.clear();
        self.either.clear();
        self.now.types.clear();
        self.now.ranges.clear();
        self.now.fixed.clear();
        self.now.ran.clear();
        self.waits = false;
        self.now.dead = false;
        self.known.clear();
        self.disjunctions.clear();
        self.breaks.clear();
        self.lambda = None;
        self.effects.made.clear();
        self.effects.routed = false;
        self.effects.pure = None;
        self.effects.building = false;
        self.effects.owed = None;
        self.this = self.instance(class);
        self.no_this = false;
        self.generator = false;
    }

    /// A property's default and the bodies of its hooks.
    fn initial(&mut self, class: u32, at: At) {
        let row = self.parts(at).first().map_or(0, |one| one.row);
        let property = self.declarations.by_row.get(&(at.file, row)).copied();
        // A constant writes its type beside its items, and a property inside its first part.
        let hint = self
            .parts(at)
            .first()
            .and_then(|&inner| self.child(inner, NodeKind::Hint))
            .or_else(|| self.child(at, NodeKind::Hint));
        let held = match (hint, property) {
            (Some(hint), _) => self.hint(hint, class, u32::MAX),
            (None, Some(member)) => self.value_of(member),
            (None, None) => ANY,
        };
        // A static's initial value runs on the first use of the statics, and builds nothing.
        let builds = property.is_some_and(|member| !self.declarations.members[member as usize].is_static);
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut row = at.row + 1;
        let mut sets = false;
        while row < end {
            let one = At { file: at.file, row };
            match self.kind(one) {
                NodeKind::PropertyConcreteItem | NodeKind::ClassLikeConstantItem => {
                    self.start(class, u32::MAX);
                    if builds && self.kind(one) == NodeKind::PropertyConcreteItem {
                        self.hold(effects::Held::Builds);
                    }
                    if let Some(&value) = self.parts(one).get(1) {
                        let got = self.value(value, held);
                        let code = if self.kind(one) == NodeKind::PropertyConcreteItem {
                            "invalid-property-default-value"
                        } else {
                            "invalid-constant-value"
                        };
                        self.take(got, held, value, code, code);
                        // A constant's member is declared by the row that writes it, and a property's inside it.
                        if let Some(&member) = self.declarations.by_row.get(&(at.file, at.row))
                            && self.kind(one) == NodeKind::ClassLikeConstantItem
                            && self.refers_back(member, value, &mut Vec::new())
                        {
                            self.found("unresolvable-class-constant", value);
                        }
                    }
                }
                // A property with accessors writes its default after them.
                NodeKind::HookedProperty => {
                    if let Some(&value) = self.parts(one).last()
                        && !matches!(self.kind(value), NodeKind::PropertyHookList | NodeKind::PropertyItem)
                    {
                        self.start(class, u32::MAX);
                        if builds {
                            self.hold(effects::Held::Builds);
                        }
                        let got = self.value(value, held);
                        let code = "invalid-property-default-value";
                        self.take(got, held, value, code, code);
                    }
                    // Its hooks are read next.
                    row += 1;
                    continue;
                }
                NodeKind::PropertyHook => {
                    let named = self.child(one, NodeKind::LocalIdentifier);
                    sets = named.is_some_and(|name| self.text(self.name(name)) != b"get");
                    row += 1;
                    continue;
                }
                NodeKind::PropertyHookConcreteExpressionBody => {
                    self.start(class, u32::MAX);
                    self.hold(if sets { effects::Held::Builds } else { effects::Held::Getter });
                    self.report.bodies += 1;
                    for part in self.parts(one) {
                        self.value(part, held);
                    }
                }
                NodeKind::Block => {
                    self.start(class, u32::MAX);
                    self.hold(if sets { effects::Held::Builds } else { effects::Held::Getter });
                    self.report.bodies += 1;
                    self.returns = held;
                    self.statement(one);
                }
                _ => {
                    row += 1;
                    continue;
                }
            }
            row = self.tables.files[at.file as usize][row as usize].end;
        }
    }

    /// Whether what is written at `at` reads the constant `member`, directly or through another constant.
    fn refers_back(&mut self, member: u32, at: At, seen: &mut Vec<u32>) -> bool {
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        for row in at.row..end {
            let one = At { file: at.file, row };
            if self.kind(one) != NodeKind::PropertyAccess {
                continue;
            }
            let Some((_, read)) = self.named_member(one) else {
                continue;
            };
            let declared = &self.declarations.members[read as usize];
            let (sort, written) = (declared.sort, declared.at);
            if sort != Sort::Constant || (written.file as usize) >= self.tables.files.len() {
                continue;
            }
            if read == member {
                return true;
            }
            if !seen.contains(&read) {
                seen.push(read);
                if self.refers_back(member, written, seen) {
                    return true;
                }
            }
        }

        false
    }

    /// Refuses `new Self.name(…)` of a constructor a class below need not declare.
    fn built_as_self(&mut self, class: u32, constructor: u32, at: At) {
        let declared = self.declarations.classes[class as usize].at;
        let written = self.declarations.members[constructor as usize].at;
        if !self.modified(declared, b"final") && !self.modified(written, b"required") {
            self.found("unsafe-instantiation", at);
        }
    }

    /// The class `new (value)(…)` at `at` creates, from the class value `written` gives in parentheses. Refuses a
    /// value that is no class, and a class whose subclasses need not keep a constructor the call fits.
    fn class_of_value(&mut self, written: At, at: At) -> Option<u32> {
        let held = self.value(written, ANY);
        if held == NEVER {
            return None;
        }
        let class = self.prelude(b"Sharp\\Class");
        if self.types.shape(held) == Shape::Union {
            let members = self.types.all[held as usize].arguments.clone();
            if members
                .iter()
                .all(|&one| self.types.shape(one) == Shape::Class && Some(self.types.all[one as usize].key) == class)
            {
                self.found("ambiguous-instantiation-target", at);
                for member in members {
                    let of = self.types.all[member as usize].arguments.first().copied();
                    if let Some(of) = of.filter(|&of| self.types.shape(of) == Shape::Class) {
                        self.created_by_value(self.types.all[of as usize].key, at);
                    }
                }

                return None;
            }
        }
        let of = (self.types.shape(held) == Shape::Class && Some(self.types.all[held as usize].key) == class)
            .then(|| self.types.all[held as usize].arguments.first().copied())
            .flatten();
        let Some(of) = of else {
            let inner = self.parts(written).first().copied().unwrap_or(written);
            self.found("invalid-class-string-expression", inner);

            return None;
        };
        if self.types.shape(of) != Shape::Class {
            return None;
        }
        let made = self.types.all[of as usize].key;
        self.created_by_value(made, at);

        Some(made)
    }

    /// Refuses a class value's `new` of a class whose subclasses need not keep the constructor.
    fn created_by_value(&mut self, made: u32, at: At) {
        let declared = self.declarations.classes[made as usize].at;
        if self.sharp(made) && !self.modified(declared, b"final") {
            let own = self.declarations.classes[made as usize].name;
            let short = self.short_name(own);
            let required = self.declarations.classes[made as usize]
                .members
                .get(&short)
                .is_some_and(|&one| self.modified(self.declarations.members[one as usize].at, b"required"));
            if !required {
                self.found("unsafe-instantiation", at);
            }
        }
    }

    /// Whether `of` is an object of a class the project writes, and all the class has no `operator`.
    fn lacks(&mut self, of: TypeId, operator: &[u8]) -> bool {
        let of = self.types.without(of, NULL);
        if self.types.shape(of) != Shape::Class {
            return false;
        }
        let class = self.types.all[of as usize].key;
        let kind = self.declarations.classes[class as usize].kind;
        if !self.sharp(class) || self.open(class) || kind != NodeKind::Class {
            return false;
        }
        let called = self.tables.names.intern(operator);

        self.find(of, called).is_none()
    }

    /// Whether `of` is a class of the analysis SDK that names what `called` did otherwise now: a `getX` method is
    /// `x`, and three methods were renamed.
    fn renamed_member(&mut self, of: TypeId, called: Name) -> bool {
        let class = self.types.all[of as usize].key;
        if !self.text(self.declarations.classes[class as usize].name).starts_with(b"Sharp\\Analysis\\") {
            return false;
        }
        let new = match self.text(called) {
            b"symbol" => b"fromSymbol".to_vec(),
            b"file" => b"fromFile".to_vec(),
            b"__toString" => b"toString".to_vec(),
            old => match old.strip_prefix(b"get") {
                Some([first, rest @ ..]) => [&[first.to_ascii_lowercase()], rest].concat(),
                _ => return false,
            },
        };
        // A getter of a literal, as `getLiteralString()`, is the property `literalStringValue`.
        let valued = [new.as_slice(), b"Value"].concat();

        [new, valued].into_iter().any(|name| {
            let name = self.tables.names.intern(&name);

            self.find(of, name).is_some()
        })
    }

    /// Whether `held` is an object with no text: its class declares no `toString()`.
    /// Whether a template shows a value of `held`: `int`, `float`, `string`, `bool` or one with a `toString()`.
    fn shown(&mut self, held: TypeId) -> bool {
        match self.types.shape(held) {
            Shape::List | Shape::Map | Shape::Set | Shape::Tuple | Shape::Null | Shape::Function => false,
            Shape::Union => self.types.all[held as usize].arguments.clone().into_iter().all(|one| self.shown(one)),
            // A value of a type the check doesn't know is left as it is, unlike one declared to be anything.
            _ => held != MIXED && held != OBJECT && !self.textless(held),
        }
    }

    fn textless(&mut self, held: TypeId) -> bool {
        if self.types.shape(held) != Shape::Class || self.open(self.types.all[held as usize].key) {
            return false;
        }
        let names = [self.tables.names.intern(b"toString"), self.tables.names.intern(b"__toString")];

        names.into_iter().all(|name| self.find(held, name).is_none())
    }

    /// The class and the member that the access at `at`, written as `Name.member`, names.
    fn named_member(&mut self, at: At) -> Option<(u32, u32)> {
        let parts = self.parts(at);
        let &[object, named] = parts.as_slice() else {
            return None;
        };
        let &written = self.parts(object).first()?;
        let (full, called) = (self.name(written), self.name(named));
        let class = self.class_named(full, object)?;
        let of = self.instance(class);

        Some((class, self.find(of, called)?.0))
    }

    /// An indexer's accessors, which take its parameters, and `value` where one sets.
    fn indexer(&mut self, class: u32, at: At) {
        let held = self.child(at, NodeKind::Hint).map_or(ANY, |hint| self.hint(hint, class, u32::MAX));
        for accessor in self.parts(at) {
            if self.kind(accessor) != NodeKind::IndexerAccessor {
                continue;
            }
            let Some(body) = self.child(accessor, NodeKind::MethodBody) else {
                continue;
            };
            let Some(&inner) = self.parts(body).first() else {
                continue;
            };
            if self.kind(inner) == NodeKind::MethodAbstractBody {
                continue;
            }
            let sets =
                self.child(accessor, NodeKind::LocalIdentifier).is_some_and(|one| self.text(self.name(one)) == b"set");
            self.start(class, u32::MAX);
            self.hold(if sets { effects::Held::Builds } else { effects::Held::Getter });
            self.report.bodies += 1;
            if let Some(list) = self.child(at, NodeKind::FunctionLikeParameterList) {
                for parameter in self.parts(list) {
                    let hint = self.child(parameter, NodeKind::Hint);
                    let taken = hint.map_or(ANY, |hint| self.hint(hint, class, u32::MAX));
                    if let Some(named) = self.child(parameter, NodeKind::DirectVariable) {
                        let called = self.name(named);
                        self.declare(called, taken, taken);
                    }
                }
            }
            if sets {
                let value = self.tables.names.intern(b"value");
                self.declare(value, held, held);
            }
            self.returns = if sets { VOID } else { held };
            self.body(inner, at);
        }
    }

    /// Refuses at `at` that production code names `class`, which a test file declares.
    fn uses_test_code(&mut self, class: u32, at: At) {
        let declared = self.declarations.classes[class as usize].at.file;
        let tested = |file: u32| self.tables.places.get(file as usize) == Some(&Place::Tests);
        if !tested(at.file) && tested(declared) {
            self.found_once("production-uses-test-code", at);
        }
    }

    /// Refuses a `.sharp` file outside the standard library that declares a namespace of the library's.
    fn reserved_namespaces(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            if self.library(file) {
                continue;
            }
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Namespace {
                    continue;
                }
                let Some(&named) = self.parts(at).iter().find(|&&one| self.name(one) != 0) else {
                    continue;
                };
                let written = self.text(self.name(named));
                if written == b"Sharp" || written.starts_with(b"Sharp\\") {
                    self.found("reserved-name-outside-library", named);
                }
            }
        }
    }

    /// Refuses what a method of `class` declares that the class can't.
    fn declares_method(&mut self, class: u32, at: At) {
        if self.kind(at) != NodeKind::Method {
            return;
        }
        let Some(named) = self.child(at, NodeKind::LocalIdentifier) else {
            return;
        };
        let called = self.declarations.classes[class as usize].name;
        let sharp = self.text(called).starts_with(b"Sharp\\");
        if sharp || self.text(self.name(named)) != b"parse" || !self.modified(at, b"static") {
            return;
        }
        let Some(&member) = self.declarations.by_row.get(&(at.file, at.row)) else {
            return;
        };
        // The engine reads each field of the type through this method, and takes its failure as a value.
        let returned = self.value_of(member);
        let own = self.instance(class);
        let reads = self.types.shape(returned) == Shape::Class
            && self.text(self.declarations.classes[self.types.all[returned as usize].key as usize].name)
                == b"Sharp\\Result"
            && self.types.all[returned as usize].arguments.first() == Some(&own);
        let taken = self.declarations.members[member as usize].parameters.len() == 1 && {
            let hint = self.declarations.members[member as usize].parameters[0].hint;
            let any = self.types.unite(MIXED, NULL);

            hint.is_some_and(|hint| self.hint(hint, class, member) == any)
        };
        if !reads || !taken {
            self.found("invalid-parse", named);
        }
    }

    /// Refuses a `using` local whose block has nothing to dispose.
    fn disposes(&mut self, parts: &[At]) {
        let value = parts
            .iter()
            .copied()
            .find(|&one| !matches!(self.kind(one), NodeKind::Hint | NodeKind::LocalTarget | NodeKind::Modifier));
        let (Some(value), Some(&held)) = (value, self.now.types.last()) else {
            return;
        };
        if held != ANY && held != NEVER && !self.is_a(held, b"Sharp\\Disposable") {
            self.found("using-not-disposable", value);
        }
    }

    /// Refuses at `named` an object of an effect class, which only a module binding creates.
    fn effect_object(&mut self, class: u32, at: At, named: At) {
        let mut all = self.ancestors(class);
        all.push(class);
        let effects: Vec<u32> = all
            .into_iter()
            .filter(|&one| {
                let declared = self.declarations.classes[one as usize].at;

                (declared.file as usize) < self.tables.files.len()
                    && self.modified(declared, b"effect")
                    && !self.modified(declared, b"abstract")
            })
            .collect();
        let effect = !effects.is_empty();
        // A test runs on fakes: an effect the tests or `Sharp.Testing` do not declare is real.
        let tested = |file: u32| self.tables.places.get(file as usize) == Some(&Place::Tests);
        let real = tested(at.file)
            && effects.iter().any(|&one| {
                let declared = &self.declarations.classes[one as usize];

                !tested(declared.at.file) && !self.text(declared.name).starts_with(b"Sharp\\Testing\\")
            });
        let bound = effect
            && (0..at.row).any(|row| {
                let one = At { file: at.file, row };

                self.kind(one) == NodeKind::Module && self.tables.files[at.file as usize][row as usize].end > at.row
            });
        if effect && !bound {
            self.found("effect-object-outside-module", named);
        }
        if real && !bound {
            self.found("real-effect-in-test", named);
        }
    }

    /// Refuses at `at` a method read as a value when its `when` must be shown at each call.
    fn conditioned_value(&mut self, member: u32, at: At) {
        let declared = &self.declarations.members[member as usize];
        let (sort, written) = (declared.sort, declared.at);
        if sort == Sort::Method
            && (written.file as usize) < self.tables.files.len()
            && self.condition_of(written).is_some()
        {
            self.found("unshown-condition", at);
        }
    }

    /// Refuses the constructor `member` that `at` names as a value: `new` alone calls it.
    fn constructor_value(&mut self, member: u32, at: At) {
        let declared = self.declarations.members[member as usize].at;
        if (declared.file as usize) < self.tables.files.len() && self.kind(declared) == NodeKind::NamedConstructor {
            self.found("named-constructor-without-new", at);
        }
    }

    fn method(&mut self, class: u32, at: At) {
        let Some(body) = self.child(at, NodeKind::MethodBody) else {
            return;
        };
        let Some(&inner) = self.parts(body).first() else {
            return;
        };
        // A method with no body still states its `when`.
        let abstracted = self.kind(inner) == NodeKind::MethodAbstractBody;
        if abstracted && self.condition_of(at).is_none() {
            return;
        }
        let member = self.declarations.by_row.get(&(at.file, at.row)).copied().unwrap_or(u32::MAX);
        if member == u32::MAX {
            return;
        }
        self.start(class, member);
        self.no_this = self.declarations.members[member as usize].is_static
            && self.declarations.members[member as usize].extends().is_none();
        self.waits = self.modified(at, b"async");
        self.report.bodies += usize::from(!abstracted);
        if self.builds_data(class, member, at) {
            self.hold(effects::Held::Builds);
            let called = self.declarations.classes[class as usize].name;
            self.effects.building = self.kind(at) == NodeKind::NamedConstructor
                || self.declarations.members[member as usize].name == self.short_name(called);
        }
        self.default_values(at, member);
        let frozen = self.readonly_method(member);
        if frozen {
            self.this = self.freeze(self.this);
        }
        if let Some(receiver) = self.declarations.members[member as usize].extends() {
            self.this = self.hint(receiver, class, member);
            if frozen {
                self.this = self.freeze(self.this);
            }
            let called = self.declarations.classes[class as usize].receiver;
            if called != 0 {
                self.declare(called, self.this, self.this);
                self.given_to_the_method();
                if !self.declarations.members[member as usize].mutates {
                    self.fix(locals::Fixed::Parameter);
                }
            }
        }
        for number in 0..self.declarations.members[member as usize].parameters.len() {
            let called = self.declarations.members[member as usize].parameters[number].name;
            let mut taken = self.parameter_of(member, number);
            // An operator's operands are readonly by definition.
            if self.operator(at) {
                taken = self.freeze(taken);
            }
            self.declare(called, taken, taken);
            self.given_to_the_method();
            self.fix(locals::Fixed::Parameter);
        }
        self.when(at);
        if abstracted {
            return;
        }
        let called = self.declarations.members[member as usize].name;
        if !self.declarations.members[member as usize].is_static {
            self.hold_to_declarations(class, called);
        }
        if let Some(initializer) = self.child(at, NodeKind::ConstructorInitializer) {
            self.constructor_call(initializer);
        }
        let returns = self.value_of(member);
        self.returns = returns;
        self.routes.clear();
        if !self.walked.contains(&(at.file, at.row)) {
            self.body(inner, at);
        }
        self.route_chains(at);
        self.keep_calls(member);
    }

    /// Whether the method `member` of `class` builds a value of it, as a constructor, a named constructor or the
    /// `parse` its type is read by, or is a method of a struct or an enum.
    fn builds_data(&mut self, class: u32, member: u32, at: At) -> bool {
        let declared = &self.declarations.classes[class as usize];
        let (called, kind) = (declared.name, declared.kind);
        let found = &self.declarations.members[member as usize];
        let (name, is_static, count) = (found.name, found.is_static, found.parameters.len());
        if matches!(kind, NodeKind::Struct | NodeKind::Enum)
            || self.kind(at) == NodeKind::NamedConstructor
            || name == self.short_name(called)
        {
            return true;
        }
        let of_any = |checker: &mut Self| {
            let taken = checker.parameter_of(member, 0);
            checker.types.is_any(taken)
        };
        if !is_static || count != 1 || self.text(name) != b"parse" || !of_any(self) {
            return false;
        }
        let returned = self.value_of(member);
        let built = self.instance(class);

        self.types.shape(returned) == Shape::Class && self.types.argument(returned, 0) == built
    }

    /// The default of each parameter of the method at `at`, against what it takes.
    fn default_values(&mut self, at: At, member: u32) {
        let Some(list) = self.child(at, NodeKind::FunctionLikeParameterList) else {
            return;
        };
        for (number, parameter) in self.parts(list).into_iter().enumerate() {
            let Some(default) = self.child(parameter, NodeKind::FunctionLikeParameterDefaultValue) else {
                continue;
            };
            if number >= self.declarations.members[member as usize].parameters.len() {
                continue;
            }
            let taken = self.parameter_of(member, number);
            for value in self.parts(default) {
                let got = self.value(value, taken);
                let code = "invalid-parameter-default-value";
                self.take(got, taken, value, code, code);
            }
        }
    }

    /// The arguments of `: super(…)` or `: this(…)`, against the constructor they call.
    fn constructor_call(&mut self, at: At) {
        let arguments = self.child(at, NodeKind::ArgumentList);
        let called = if self.text(self.name(at)) == b"this" {
            Some(self.this)
        } else {
            self.above(self.this).into_iter().next()
        };
        let constructor = called.and_then(|of| {
            let class = (self.types.shape(of) == Shape::Class).then(|| self.types.all[of as usize].key)?;
            let short = self.short_name(self.declarations.classes[class as usize].name);

            self.find(of, short)
        });
        match constructor {
            Some((member, mut given)) => {
                let start = self.effects.made.len();
                self.given(member, arguments, &mut given, at);
                // The constructor this one calls writes the object being built.
                let takes = self.takes(arguments);
                self.ran(at, false, member | effects::OWN | takes, start);
            }
            None => self.loose(arguments),
        }
    }

    /// Checks what a `yield` gives against the key and element of the method's `Iterable`.
    fn yields(&mut self, parts: &[At]) {
        let (element, key) = if self.types.shape(self.returns) == Shape::Iterable {
            let all = &self.types.all[self.returns as usize].arguments;

            (all.first().copied(), all.get(1).copied())
        } else {
            (None, None)
        };
        for &one in parts {
            let inner = self.parts(one);
            match self.kind(one) {
                NodeKind::YieldSpread | NodeKind::YieldFrom => {
                    let Some(&over) = inner.last() else {
                        continue;
                    };
                    let over_type = self.value(over, ANY);
                    let (given, by) = self.iterated(over_type);
                    if self.types.is_any(over_type) || self.scalar(over_type) {
                        self.found("yield-from-non-iterable", over);
                    }
                    if let (Some(element), Some(given)) = (element, given)
                        && !self.fits(given, element)
                    {
                        self.found("yield-from-invalid-value-type", over);
                    }
                    if let (Some(key), Some(by)) = (key, by)
                        && !self.fits(by, key)
                    {
                        self.found("yield-from-invalid-key-type", over);
                    }
                }
                _ => {
                    let pair = inner.len() == 2;
                    for (number, &part) in inner.iter().enumerate() {
                        let is_key = pair && number == 0;
                        let wanted = if is_key { key } else { element };
                        let got = self.value(part, wanted.unwrap_or(ANY));
                        if let Some(wanted) = wanted
                            && !self.fits(got, wanted)
                        {
                            let code = if is_key { "invalid-yield-key-type" } else { "invalid-yield-value-type" };
                            self.found(code, part);
                        }
                    }
                }
            }
        }
    }

    /// The element and the key that iterating a value of `over` gives, where its type says. A map's element is its
    /// pair.
    fn iterated(&mut self, over: TypeId) -> (Option<TypeId>, Option<TypeId>) {
        let all = self.types.all[over as usize].arguments.clone();
        match self.types.shape(over) {
            Shape::List | Shape::Set => (all.first().copied(), None),
            Shape::Iterable => (all.first().copied(), all.get(1).copied()),
            Shape::Map => (Some(self.types.make(Shape::Tuple, 0, &all)), None),
            _ => (None, None),
        }
    }

    /// Refuses a `catch` of what nothing throws, or of one type twice.
    fn catchable(&mut self, at: At) {
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut written: Vec<Name> = Vec::new();
        for row in at.row..end {
            let one = At { file: at.file, row };
            if matches!(self.kind(one), NodeKind::Identifier | NodeKind::LocalIdentifier) {
                let name = self.name(one);
                if written.contains(&name) {
                    self.found("duplicate-caught-type", one);
                }
                written.push(name);
            }
        }
        let caught = self.hint(at, self.class, self.member);
        let each = match self.types.shape(caught) {
            Shape::Union => self.types.all[caught as usize].arguments.to_vec(),
            _ => vec![caught],
        };
        let mut valid = false;
        for one in each {
            let held = match self.types.shape(one) {
                // What a type parameter catches is what its bound says.
                Shape::Parameter => self.bound_of(one),
                Shape::Class => Some(one),
                _ => {
                    valid = true;
                    continue;
                }
            };
            let enumerated = held.is_some_and(|held| {
                self.declarations.classes[self.types.all[held as usize].key as usize].kind == NodeKind::Enum
            });
            if enumerated {
                self.found("invalid-catch-type-not-class-or-interface", at);
                continue;
            }
            let catches = held.is_some_and(|held| self.throwable(held) || self.interface(held));
            // A type parameter is caught as a `Throwable` whatever its bound.
            valid |= catches || self.types.shape(one) == Shape::Parameter;
            if !catches {
                self.found("catch-type-not-throwable", at);
            }
        }
        if !valid {
            self.found("no-valid-catch-type-found", at);
        }
    }

    fn interface(&self, of: TypeId) -> bool {
        self.types.shape(of) == Shape::Class
            && self.declarations.classes[self.types.all[of as usize].key as usize].kind == NodeKind::Interface
    }

    /// Refuses PHP#'s `Error` where the `catch` hint at `at` names it.
    fn caught_errors(&mut self, at: At) {
        let caught = self.hint(at, self.class, self.member);
        let each = match self.types.shape(caught) {
            Shape::Union => self.types.all[caught as usize].arguments.to_vec(),
            _ => vec![caught],
        };
        for one in each {
            if self.types.shape(one) != Shape::Class {
                continue;
            }
            let class = self.types.all[one as usize].key;
            if self.text(self.declarations.classes[class as usize].name) == b"Sharp\\Error" {
                self.found("invalid-catch-type", at);
            }
        }
    }

    /// A method's body of either form, against what it returns.
    fn body(&mut self, inner: At, at: At) {
        match self.kind(inner) {
            NodeKind::MethodExpressionBody => {
                for part in self.parts(inner) {
                    let value = self.value(part, self.returns);
                    if self.returns != VOID {
                        self.take(value, self.returns, part, "invalid-return-statement", "nullable-return-statement");
                    }
                }
            }
            _ => {
                let yields = (inner.row..self.tables.files[inner.file as usize][inner.row as usize].end)
                    .any(|row| self.kind(At { file: inner.file, row }) == NodeKind::Yield);
                self.generator = yields;
                self.statement(inner);
                if !self.now.dead && self.returns != VOID && !yields {
                    self.found("missing-return-statement", at);
                    // What never returns is refused where it would.
                    if self.returns == NEVER
                        && let Some(found) = self.report.found.last_mut()
                    {
                        found.closing = true;
                    }
                }
            }
        }
    }

    // ---- locals

    fn declare(&mut self, called: Name, declared: TypeId, now: TypeId) {
        self.locals.push(Local {
            name: called,
            declared,
            kept: None,
            origin: owned::Origin::Other,
            from: None,
            fixed: None,
            unrun: None,
            tested: None,
            unknown: false,
            absent: false,
        });
        self.now.types.push(now);
        self.now.ran.push(false);
        self.now.fixed.push(fixed::NOTHING);
        self.now.ranges.push(ranges::ALL);
    }

    fn local(&self, called: Name) -> Option<usize> {
        self.locals.iter().rposition(|one| one.name == called)
    }

    /// Drops the locals declared since there were `count`.
    fn leave(&mut self, count: usize) {
        self.lost(count);
        let unrun: Vec<At> = self.locals[count.min(self.locals.len())..].iter().filter_map(|one| one.unrun).collect();
        for at in unrun {
            self.found("async-not-awaited", at);
        }
        self.locals.truncate(count);
        self.now.ran.truncate(count);
        self.either.retain(|group| group.iter().all(|&local| local < count));
        self.now.types.truncate(count);
        self.now.ranges.truncate(count);
        self.now.fixed.truncate(count);
    }

    fn merge(&mut self, other: &Locals) {
        if other.dead {
            return;
        }
        if self.now.dead {
            let count = self.now.types.len();
            self.now.types.clone_from(&other.types);
            self.now.types.resize(count, ANY);
            self.now.ranges.clone_from(&other.ranges);
            self.now.fixed.clone_from(&other.fixed);
            self.now.fixed.resize(count, fixed::NOTHING);
            self.now.ran.clone_from(&other.ran);
            self.now.ran.resize(count, false);
            self.now.ranges.resize(count, ranges::ALL);
            self.now.dead = false;

            return;
        }
        for (mine, &theirs) in self.now.ran.iter_mut().zip(&other.ran) {
            *mine |= theirs;
        }
        for (mine, &theirs) in self.now.fixed.iter_mut().zip(&other.fixed) {
            if *mine != theirs {
                *mine = fixed::NOTHING;
            }
        }
        for (mine, &theirs) in self.now.ranges.iter_mut().zip(&other.ranges) {
            *mine = (mine.0.min(theirs.0), mine.1.max(theirs.1));
        }
        for (mine, &theirs) in self.now.types.iter_mut().zip(&other.types) {
            if *mine != theirs {
                *mine = self.types.unite(*mine, theirs);
            }
        }
    }

    /// Gives each local the type it had in `from`. A name a condition bound since then keeps its own.
    fn restore(&mut self, from: &Locals) {
        let count = self.locals.len();
        let bound = self.now.types.split_off(from.types.len().min(self.now.types.len()));
        self.now.types.clone_from(&from.types);
        self.now.types.extend(bound);
        self.now.types.resize(count, ANY);
        self.now.ranges.clone_from(&from.ranges);
        self.now.fixed.clone_from(&from.fixed);
        self.now.fixed.resize(count, fixed::NOTHING);
        self.now.ran.clone_from(&from.ran);
        self.now.ran.resize(count, false);
        self.now.ranges.resize(count, ranges::ALL);
        self.now.dead = from.dead;
    }

    // ---- conditions

    /// The local a row reads by its name.
    fn read(&mut self, at: At) -> Option<usize> {
        if self.kind(at) != NodeKind::ConstantAccess {
            return None;
        }
        let full = self.parts(at).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(full);

        self.local(short)
    }

    /// What `condition` says of single locals when it is `yes`.
    fn atoms(&mut self, condition: At, yes: bool, out: &mut Vec<Atom>) {
        let parts = self.parts(condition);
        match self.kind(condition) {
            NodeKind::Parenthesized => {
                if let Some(&inner) = parts.first() {
                    self.atoms(inner, yes, out);
                }
            }
            NodeKind::UnaryPrefix if parts.len() == 2 && self.text(self.name(parts[0])) == b"!" => {
                self.atoms(parts[1], !yes, out);
            }
            NodeKind::Binary if parts.len() == 3 => {
                let operator = self.text(self.name(parts[1])).to_vec();
                match operator.as_slice() {
                    b"&&" | b"||" => {
                        if (operator == b"&&") == yes {
                            self.atoms(parts[0], yes, out);
                            self.atoms(parts[2], yes, out);
                        }
                    }
                    b"==" | b"!=" | b"===" | b"!==" => {
                        let same = operator.starts_with(b"==") == yes;
                        // The literal may stand on either side.
                        let written =
                            |of: &Self, at| matches!(of.kind(at), NodeKind::Literal | NodeKind::LiteralString);
                        let (tested, literal) =
                            if written(self, parts[0]) { (parts[2], parts[0]) } else { (parts[0], parts[2]) };
                        if let Some(local) = self.read(tested) {
                            let test = if written(self, literal) {
                                Some(u64::from(self.name(literal)))
                            } else {
                                self.case_named(literal).map(|case| (2 << 32) | u64::from(case))
                            };
                            if let Some(test) = test {
                                out.push(Atom { local: local as u32, test, holds: same });
                            }
                        }
                    }
                    _ => {}
                }
            }
            NodeKind::Is if parts.len() == 2 => {
                if let Some(local) = self.read(parts[0]) {
                    let mut pattern = parts[1];
                    let mut holds = yes;
                    while let Some(&inner) = self.parts(pattern).first() {
                        match self.kind(inner) {
                            NodeKind::NotPattern => holds = !holds,
                            NodeKind::Pattern => {}
                            _ => break,
                        }
                        pattern = inner;
                    }
                    if let Some(&tested) = self.parts(pattern).first() {
                        let test = match self.kind(tested) {
                            NodeKind::TypePattern => {
                                let hint = self.child(tested, NodeKind::Hint);
                                match hint.and_then(|hint| self.case(hint)) {
                                    Some(case) => (2 << 32) | u64::from(case),
                                    None => {
                                        let wanted = hint.map_or(ANY, |hint| self.hint(hint, self.class, self.member));
                                        (1 << 32) | u64::from(wanted)
                                    }
                                }
                            }
                            NodeKind::Literal => u64::from(self.name(tested)),
                            NodeKind::PropertyAccess => match self.parts(tested).get(1) {
                                Some(&case) => (2 << 32) | u64::from(self.name(case)),
                                None => return,
                            },
                            _ => return,
                        };
                        out.push(Atom { local: local as u32, test, holds });
                    }
                }
            }
            NodeKind::MethodCall => {
                let tested = self.tested_by(condition, b"is_resource");
                if let Some(local) = tested.and_then(|tested| self.read(tested)) {
                    let test = (1 << 32) | u64::from(self.types.resource());
                    out.push(Atom { local: local as u32, test, holds: yes });
                }
                // A string `is_numeric` refuses is still a string.
                let tested = self.tested_by(condition, b"is_numeric").filter(|_| yes);
                if let Some(local) = tested.and_then(|tested| self.read(tested)) {
                    let test = (1 << 32) | u64::from(self.types.numeric());
                    out.push(Atom { local: local as u32, test, holds: yes });
                }
            }
            NodeKind::ConstantAccess => {
                if let Some(local) = self.read(condition) {
                    out.push(Atom { local: local as u32, test: u64::MAX, holds: yes });
                }
            }
            _ => {}
        }
    }

    /// Whether the string literal at `at` reads as a number.
    fn numeric_text(&self, at: At) -> bool {
        let written = self.text(self.name(at));
        let inner = written.get(1..written.len().saturating_sub(1)).unwrap_or_default();

        std::str::from_utf8(inner).is_ok_and(|inner| inner.trim_start().parse::<f64>().is_ok_and(f64::is_finite))
    }

    /// The local `at` compares with a string literal.
    fn literal_compared(&mut self, at: At) -> Option<usize> {
        let parts = self.parts(at);
        let &[first, operator, second] = parts.as_slice() else {
            return None;
        };
        let compares = self.kind(at) == NodeKind::Binary
            && self.text(self.name(operator)) == b"=="
            && self.kind(second) == NodeKind::LiteralString;

        compares.then(|| self.read(first)).flatten()
    }

    /// The value `global.<function>(…)` tests, when `at` is that call.
    fn tested_by(&mut self, at: At, function: &[u8]) -> Option<At> {
        let parts = self.parts(at);
        let (&before, &after) = (parts.first()?, parts.get(1)?);
        if self.kind(at) != NodeKind::MethodCall || !self.global(before) {
            return None;
        }
        let called = self.name(after);
        if self.text(called) != function {
            return None;
        }
        let argument = *self.parts(self.child(at, NodeKind::ArgumentList)?).first()?;

        self.parts(argument).last().copied()
    }

    /// Whether `at` is true or false from what is written alone.
    fn constant(&mut self, at: At) -> Option<bool> {
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Literal => match self.text(self.name(at)) {
                b"true" => Some(true),
                b"false" => Some(false),
                _ => None,
            },
            NodeKind::Parenthesized => self.constant(*parts.first()?),
            // A list is no resource and no number.
            NodeKind::MethodCall => {
                let tested = self.tested_by(at, b"is_resource").or_else(|| self.tested_by(at, b"is_numeric"))?;

                (self.kind(tested) == NodeKind::Array).then_some(false)
            }
            NodeKind::UnaryPrefix if parts.len() == 2 && self.text(self.name(parts[0])) == b"!" => {
                self.constant(parts[1]).map(|inner| !inner)
            }
            NodeKind::ConstantAccess if !self.declared_read => {
                let read = self.read(at)?;
                let local = &self.locals[read];
                match (local.fixed, local.from) {
                    (Some(locals::Fixed::Const), Some(from)) => self.constant(from),
                    _ => None,
                }
            }
            NodeKind::Binary if parts.len() == 3 => {
                let (left, right) = (self.number(parts[0])?, self.number(parts[2])?);
                match self.text(self.name(parts[1])) {
                    b"==" | b"===" => Some(left == right),
                    b"!=" | b"!==" => Some(left != right),
                    b"<" => Some(left < right),
                    b">" => Some(left > right),
                    b"<=" => Some(left <= right),
                    b">=" => Some(left >= right),
                    _ => None,
                }
            }
            NodeKind::Is if parts.len() == 2 => {
                let mut pattern = parts[1];
                while self.kind(pattern) == NodeKind::Pattern {
                    pattern = *self.parts(pattern).first()?;
                }
                if self.kind(pattern) != NodeKind::TypePattern {
                    return None;
                }
                let hint = self.child(pattern, NodeKind::Hint)?;
                if self.case(hint).is_some() {
                    return None;
                }
                let wanted = self.hint(hint, self.class, self.member);
                let of = self.type_at(parts[0]);
                if self.types.is_any(of) || self.types.holds(of, NULL) {
                    return None;
                }
                if self.always_is(of, wanted) {
                    return Some(true);
                }
                self.never_both(of, wanted).then_some(false)
            }
            _ => None,
        }
    }

    /// The number `at` is written to be, or the only one its local can hold.
    fn number(&mut self, at: At) -> Option<i64> {
        if self.kind(at) == NodeKind::LiteralInteger {
            return self.integer(at);
        }
        let local = self.read(at)?;
        let (low, high) = self.now.ranges[local];

        (low == high).then_some(low)
    }

    /// The name of the case a pattern's hint tests, when it tests a case rather than a type.
    fn case(&mut self, hint: At) -> Option<Name> {
        let called = self.parts(hint).first().map(|&one| self.name(one))?;
        let text = self.tables.names.text(called);
        let split = text.iter().rposition(|&byte| byte == b'\\')?;
        let (enumeration, case) = (text[..split].to_vec(), text[split + 1..].to_vec());
        let enumeration = self.tables.names.intern(&enumeration);
        let class = self.class_named(enumeration, hint)?;
        let case = self.tables.names.intern(&case);
        let member = *self.declarations.classes[class as usize].members.get(&case)?;

        // A machine's case is a class, which a pattern tests as a type.
        let tests =
            self.declarations.members[member as usize].sort == Sort::Case && self.case_class(class, member).is_none();

        tests.then_some(called)
    }

    /// The class the case `member` of the machine `machine` runs as, spec section 20.2.
    fn case_class(&mut self, machine: u32, member: u32) -> Option<u32> {
        let full = [
            self.text(self.declarations.classes[machine as usize].name),
            b"\\",
            self.text(self.declarations.members[member as usize].name),
        ]
        .concat();
        let full = self.tables.names.intern(&full);

        self.declarations.by_name.get(&full).copied()
    }

    /// The values a pattern compares with, as `Kind.Case`.
    fn tested(&mut self, pattern: At) {
        match self.kind(pattern) {
            NodeKind::TypePattern => {}
            NodeKind::PropertyAccess => {
                // A case in a pattern is one of the tested value's cases, whose type arguments it has.
                self.testing = true;
                self.value(pattern, ANY);
                self.testing = false;
            }
            _ => {
                for part in self.parts(pattern) {
                    self.tested(part);
                }
            }
        }
    }

    /// Refuses each local, parameter or `this` a pattern compares with: a pattern takes types and constants only, and
    /// `when` compares a value.
    fn compared_reads(&mut self, pattern: At) {
        let end = self.tables.files[pattern.file as usize][pattern.row as usize].end;
        for row in pattern.row + 1..end {
            let one = At { file: pattern.file, row };
            let named = match self.kind(one) {
                NodeKind::ConstantAccess => Some(one),
                NodeKind::TypePattern => match self.parts(one).as_slice() {
                    &[hint] => self.parts(hint).first().copied(),
                    _ => None,
                },
                _ => None,
            };
            let Some(named) = named else {
                continue;
            };
            let full = match self.kind(named) {
                NodeKind::ConstantAccess => self.parts(named).first().map_or(0, |&name| self.name(name)),
                _ => self.name(named),
            };
            let short = self.short_name(full);
            let this = self.kind(one) == NodeKind::ConstantAccess && self.text(short) == b"this";
            if this || self.local(short).is_some() {
                self.found("replaced-by-syntax", named);
                if self.kind(one) == NodeKind::TypePattern {
                    self.compared_names.push((named.file, named.row));
                }
            }
        }
    }

    /// Refuses `new Class.name` with no parentheses that a member is read through.
    fn bare_new(&mut self, at: At) {
        if self.kind(at) != NodeKind::Instantiation
            || self.child(at, NodeKind::ArgumentList).is_some()
            || self.child(at, NodeKind::ObjectInitializer).is_some()
            || self.child(at, NodeKind::ConstructorName).is_none()
        {
            return;
        }
        let Some(&named) = self.parts(at).first() else {
            return;
        };
        let full = self.name(named);
        if self.class_named(full, named).is_some() {
            self.found("replaced-by-syntax", at);
        }
    }

    /// Declares each name a pattern binds, as the type the pattern tests it to be.
    fn bind(&mut self, pattern: At) {
        let end = self.tables.files[pattern.file as usize][pattern.row as usize].end;
        for row in pattern.row + 1..end {
            let one = At { file: pattern.file, row };
            // A list's rest is bound as the type written before its name.
            if !matches!(self.kind(one), NodeKind::TypePattern | NodeKind::RestPattern) {
                continue;
            }
            let Some(hint) = self.child(one, NodeKind::Hint) else {
                continue;
            };
            let bound = self.child(one, NodeKind::LocalIdentifier);
            // A pattern with parts of its own names an enum's case, which is no type.
            if bound.is_none() && self.parts(one).len() > 1 {
                continue;
            }
            let wanted = self.hint(hint, self.class, self.member);
            let Some(bound) = bound else {
                continue;
            };
            let called = self.name(bound);
            self.declare(called, wanted, wanted);
        }
    }

    /// The name of the case `at` writes as `Name.case`.
    fn case_named(&mut self, at: At) -> Option<Name> {
        if self.kind(at) != NodeKind::PropertyAccess {
            return None;
        }
        let (_, member) = self.named_member(at)?;
        let declared = &self.declarations.members[member as usize];

        (declared.sort == Sort::Case).then_some(declared.name)
    }

    /// Whether `atom` says a local is one value where `known` says it is another.
    fn contradicts(&self, atom: &Atom, known: &Atom) -> bool {
        let value = |test: u64| test >> 32 == 2 || test >> 32 == 0 && self.text(test as u32) != b"null";

        atom.holds
            && known.holds
            && atom.local == known.local
            && atom.test != known.test
            && value(atom.test)
            && value(known.test)
    }

    /// Whether the conditions above leave the local of `atom` no case but the one it names.
    fn only_case(&self, atom: &Atom) -> bool {
        if atom.test >> 32 != 2 {
            return false;
        }
        let of = self.now.types[atom.local as usize];
        if self.types.shape(of) != Shape::Class {
            return false;
        }
        let ruled = |name: Name| {
            let test = (2 << 32) | u64::from(name);
            self.known.iter().any(|known| !known.holds && known.local == atom.local && known.test == test)
        };
        let class = &self.declarations.classes[self.types.all[of as usize].key as usize];
        class.kind == NodeKind::Enum
            && class.members.values().map(|&member| &self.declarations.members[member as usize]).all(|one| {
                one.sort != Sort::Case || u64::from(one.name) == u64::from(atom.test as u32) || ruled(one.name)
            })
    }

    /// Says when `condition` contradicts, or only repeats, what the conditions above it say.
    fn paradox(&mut self, condition: At) {
        if self.decided(condition) {
            return;
        }
        let mut atoms = Vec::new();
        self.atoms(condition, true, &mut atoms);
        for atom in &atoms {
            let null = atom.test < 1 << 32 && self.text(atom.test as u32) == b"null";
            let repeated = self.known.iter().find(|known| known.local == atom.local && known.test == atom.test);
            let contradicted = self.known.iter().any(|known| self.contradicts(atom, known));
            let always = match repeated {
                Some(known) => known.holds == atom.holds,
                None if contradicted => false,
                None if self.only_case(atom) => atom.holds,
                None => {
                    let current = self.now.types[atom.local as usize];
                    let absent = self.locals.get(atom.local as usize).is_some_and(|local| local.absent);
                    if !null || absent || self.types.is_any(current) || self.types.holds(current, NULL) {
                        continue;
                    }

                    !atom.holds
                }
            };
            match self.kind(condition) {
                NodeKind::Binary => self.found_once("redundant-comparison", condition),
                NodeKind::Is => {
                    if !always {
                        self.found("impossible-type-comparison", condition);
                    }
                    if null {
                        self.found_once("redundant-comparison", condition);
                    }
                }
                _ => {}
            }
            self.found(if always { "redundant-condition" } else { "impossible-condition" }, condition);

            return;
        }
        self.dead_end(condition, &atoms);
    }

    fn assume(&mut self, condition: At, yes: bool) {
        let mut atoms = Vec::new();
        self.atoms(condition, yes, &mut atoms);
        for atom in &atoms {
            let local = atom.local as usize;
            let current = self.now.types[local];
            // Today's check takes a value nothing declares to be no value at all once it is no one case or type.
            // A type is ruled out for good only after an `if` or a loop asked for it.
            let tested =
                (atom.test >> 32 == 2 || atom.test >> 32 == 1 && self.condition_at == Some(condition)) && !atom.holds;
            if tested && self.locals.get(local).is_some_and(|local| local.unknown) {
                self.now.types[local] = NEVER;
            } else if atom.test >> 32 == 1 {
                let wanted = atom.test as u32;
                // A test for what the value never is leaves nothing.
                self.now.types[local] = match atom.holds {
                    true if self.never_both(current, wanted) => NEVER,
                    true => wanted,
                    false => self.types.without(current, wanted),
                };
            } else if atom.test != u64::MAX {
                let tested = match self.text(atom.test as u32) {
                    b"null" => NULL,
                    b"false" => FALSE,
                    _ => continue,
                };
                if atom.holds && tested == NULL {
                    // A value that is never null leaves nothing where it is tested to be null.
                    let may = self.types.is_any(current) || self.types.holds(current, NULL);
                    self.now.types[local] = if may { NULL } else { NEVER };
                } else if !atom.holds {
                    self.now.types[local] = self.types.without(current, tested);
                }
            }
        }
        self.known.extend(atoms);
        let mut found = Vec::new();
        self.sides(condition, yes, &mut found);
        for sides in found {
            // No local is numbered this, so the mark is no fact about one.
            self.known.push(Atom { local: u32::MAX, test: self.disjunctions.len() as u64, holds: true });
            self.disjunctions.push(sides);
        }
        self.last_one();
        self.narrow(condition, yes);
    }

    /// The disjunctions `condition` says hold when it is `yes`, each as one fact of each of its sides.
    fn sides(&mut self, condition: At, yes: bool, out: &mut Vec<Vec<Atom>>) {
        let parts = self.parts(condition);
        match self.kind(condition) {
            NodeKind::Parenthesized => {
                if let Some(&inner) = parts.first() {
                    self.sides(inner, yes, out);
                }
            }
            NodeKind::UnaryPrefix if parts.len() == 2 && self.text(self.name(parts[0])) == b"!" => {
                self.sides(parts[1], !yes, out);
            }
            NodeKind::Binary if parts.len() == 3 && matches!(self.text(self.name(parts[1])), b"&&" | b"||") => {
                if (self.text(self.name(parts[1])) == b"&&") == yes {
                    self.sides(parts[0], yes, out);
                    self.sides(parts[2], yes, out);
                } else {
                    let mut either = Vec::new();
                    if self.side(parts[0], yes, &mut either) && self.side(parts[2], yes, &mut either) {
                        out.push(either);
                    }
                }
            }
            _ => {}
        }
    }

    /// Adds to `either` what one side of a disjunction says, and answers whether it says anything.
    fn side(&mut self, at: At, yes: bool, either: &mut Vec<Atom>) -> bool {
        let mut inner = Vec::new();
        self.sides(at, yes, &mut inner);
        let mut atoms = Vec::new();
        self.atoms(at, yes, &mut atoms);
        match (atoms.len(), inner.len()) {
            (1, _) => either.append(&mut atoms),
            (0, 1) => either.append(&mut inner[0]),
            _ => return false,
        }

        true
    }

    /// Whether `facts` rule out every side of a disjunction.
    fn ruled_out(&self, sides: &[Atom], facts: &[Atom]) -> bool {
        sides.iter().all(|side| {
            facts.iter().any(|fact| {
                side.local == fact.local && side.test == fact.test && side.holds != fact.holds
                    || self.contradicts(side, fact)
            })
        })
    }

    /// Says when `condition` and the conditions above it leave a disjunction no side.
    fn dead_end(&mut self, condition: At, atoms: &[Atom]) {
        let mut facts = self.known.clone();
        facts.extend_from_slice(atoms);
        let above = self.known.iter().filter(|mark| mark.local == u32::MAX);
        let paradox = above.into_iter().any(|mark| self.ruled_out(&self.disjunctions[mark.test as usize], &facts));
        let mut own = Vec::new();
        self.sides(condition, true, &mut own);
        if paradox {
            self.found_once("paradoxical-condition", condition);
        }
        if paradox || own.iter().any(|sides| self.ruled_out(sides, &facts)) {
            self.found_once("impossible-condition", condition);
        }
    }

    /// Forgets what was known of a local once it is assigned.
    fn assigned(&mut self, local: usize) {
        // A disjunction that names the local says nothing now.
        let disjunctions = &self.disjunctions;
        self.known.retain(|atom| match atom.local {
            u32::MAX => disjunctions[atom.test as usize].iter().all(|side| side.local as usize != local),
            of => of as usize != local,
        });
        self.now.ranges[local] = ranges::ALL;
    }

    fn condition(&mut self, at: At) -> TypeId {
        let value = self.value(at, BOOL);
        if !self.fits(value, BOOL) {
            self.found("invalid-operand", at);
        }
        let never_tested = self.kind(at) == NodeKind::MethodCall && self.constant(at) == Some(false);
        if self.never == Some(at) || never_tested {
            self.found("impossible-condition", at);
        }
        self.paradox(at);

        value
    }

    /// The condition of an `if` or a loop. One that is true or false from what is written is refused as that, and a
    /// loop that is always `true` is how a loop is written to leave by `break`.
    fn statement_condition(&mut self, at: At, looped: bool) {
        self.condition_at = Some(at);
        let value = self.value(at, BOOL);
        if !self.fits(value, BOOL) || self.untyped(value) {
            self.found("invalid-operand", at);
        }
        match self.constant(at) {
            None if self.never_listed(at) == Some(true) => self.found("redundant-condition", at),
            None if self.never_listed(at) == Some(false) => {
                self.found("impossible-type-comparison", at);
                self.found("impossible-condition", at);
            }
            None if self.never == Some(at) => self.found("impossible-condition", at),
            Some(true) if looped => {}
            Some(always) => {
                match self.kind(at) {
                    NodeKind::Binary => self.found_once("redundant-comparison", at),
                    NodeKind::Is if always => self.found("redundant-type-comparison", at),
                    NodeKind::Is => self.found_once("impossible-type-comparison", at),
                    _ => {}
                }
                self.found(if always { "redundant-condition" } else { "impossible-condition" }, at);
            }
            None => self.paradox(at),
        }
    }

    // ---- statements

    /// Whether the statement `at` only reads or writes down a value. What it computes besides is the semantic pass's.
    fn does_nothing(&self, at: At) -> bool {
        match self.kind(at) {
            NodeKind::Literal
            | NodeKind::LiteralInteger
            | NodeKind::LiteralFloat
            | NodeKind::LiteralString
            | NodeKind::CompositeString
            | NodeKind::ConstantAccess
            | NodeKind::PropertyAccess
            | NodeKind::NullSafePropertyAccess
            | NodeKind::ArrowFunction
            | NodeKind::Closure
            | NodeKind::Array => true,
            // `??`, `&&` and `||` may run their right side for what it does.
            NodeKind::Binary => {
                let parts = self.parts(at);
                parts.len() == 3
                    && !(matches!(self.text(self.name(parts[1])), b"??" | b"&&" | b"||" | b"and" | b"or")
                        && matches!(
                            self.kind(self.unwrapped(parts[2])),
                            NodeKind::MethodCall
                                | NodeKind::NullSafeMethodCall
                                | NodeKind::StaticMethodCall
                                | NodeKind::FunctionCall
                                | NodeKind::Assignment
                                | NodeKind::Instantiation
                                | NodeKind::Throw
                        ))
            }
            _ => false,
        }
    }

    fn statement(&mut self, at: At) {
        let parts = self.parts(at);
        if self.kind(at) == NodeKind::Emit {
            let awaited = self.text(self.name(at)) == b"await";
            if !awaited {
                self.found("async-not-awaited", at);
            } else if !self.waits {
                self.found("await-outside-async", at);
            }
            let events = self.tables.names.intern(b"Sharp\\Events");
            let events = self.effect_named(events, at);
            let emitted = self.effect_entry(vec![events]);
            self.ran(at, false, emitted, self.effects.made.len());
        }
        match self.kind(at) {
            NodeKind::Block => {
                let count = self.locals.len();
                let known = self.known.len();
                for (number, one) in parts.into_iter().enumerate() {
                    if self.now.dead {
                        // A block entered from code that never finishes is refused there.
                        if number > 0 {
                            self.found("unevaluated-code", one);
                        }
                        break;
                    }
                    self.statement(one);
                }
                self.leave(count);
                self.known.truncate(known);
            }
            NodeKind::ExpressionStatement => {
                for one in parts {
                    self.alone = Some(one);
                    let held = self.value(one, ANY);
                    if self.does_nothing(one) {
                        self.found("unused-statement", one);
                    }
                    if self.is_a(held, b"Sharp\\Result") {
                        self.found("discarded-result", one);
                    }
                    if self.run(held) != held {
                        self.found("async-not-awaited", one);
                    }
                    // A `throw` inside an expression, as `?? throw`, leaves the statements after it reached.
                    self.now.dead |= self.kind(one) == NodeKind::Throw;
                }
            }
            NodeKind::LocalDeclaration => {
                let constant = self.text(self.name(at)) == b"const";
                self.declaration(&parts, constant);
                if self.text(self.name(at)) == b"using" {
                    self.disposes(&parts);
                }
            }
            NodeKind::Return => {
                match parts.first() {
                    Some(&returned) => {
                        let reached = !self.now.dead;
                        let value = self.value(returned, self.returns);
                        // What a call that never returns gives is nothing to hand on.
                        if reached
                            && value == NEVER
                            && matches!(
                                self.kind(self.unwrapped(returned)),
                                NodeKind::MethodCall | NodeKind::StaticMethodCall | NodeKind::FunctionCall
                            )
                        {
                            self.found("never-return", returned);
                        }
                        if let Some(all) = self.lambda {
                            self.lambda = Some(self.types.unite(all, value));
                        } else if self.generator && self.types.shape(self.returns) == Shape::Iterable {
                            self.found("hidden-generator-return", returned);
                        } else if self.returns == VOID && value != VOID {
                            self.found("invalid-return-statement", at);
                        } else {
                            let returns = self.returns;
                            let before = self.report.found.len();
                            self.take(value, returns, at, "invalid-return-statement", "nullable-return-statement");
                            let added = self.report.found.get(before);
                            if added.is_some_and(|found| found.code == "nullable-return-statement") {
                                self.found("invalid-return-statement", at);
                            }
                        }
                    }
                    None if self.returns != VOID && self.lambda.is_none() && !self.generator => {
                        self.found("invalid-return-statement", at);
                    }
                    None => {
                        if let Some(all) = self.lambda {
                            self.lambda = Some(self.types.unite(all, VOID));
                        }
                    }
                }
                self.now.dead = true;
            }
            NodeKind::If => self.branch(&parts),
            NodeKind::While | NodeKind::DoWhile | NodeKind::For | NodeKind::ForOf => {
                let entered = self.enter_loop();
                self.repeat(at, &parts);
                self.leave_loop(entered);
            }
            NodeKind::Try => {
                let before = self.now.clone();
                let mut reached = false;
                for &one in &parts {
                    match self.kind(one) {
                        NodeKind::Block => {
                            self.statement(one);
                            reached = !self.now.dead;
                        }
                        _ => {
                            let after = self.now.clone();
                            self.restore(&before);
                            self.merge(&after);
                            let count = self.locals.len();
                            let caught = self.child(one, NodeKind::DirectVariable);
                            let hint = self.child(one, NodeKind::Hint);
                            if let Some(caught) = caught {
                                let wanted = hint.map_or(ANY, |hint| self.hint(hint, self.class, self.member));
                                let called = self.name(caught);
                                self.declare(called, wanted, wanted);
                            }
                            if let Some(hint) = hint {
                                self.caught_tests(hint);
                                self.catchable(hint);
                                self.caught_errors(hint);
                            }
                            if let Some(block) = self.child(one, NodeKind::Block) {
                                self.statement(block);
                            }
                            self.leave(count);
                            if self.kind(one) == NodeKind::TryFinallyClause {
                                reached &= !self.now.dead;
                            } else {
                                reached |= !self.now.dead;
                            }
                            self.merge(&after);
                        }
                    }
                }
                self.now.dead |= !reached;
            }
            NodeKind::Break => {
                if self.breaks.is_empty() {
                    self.found("invalid-break", at);
                }
                if let Some(taken) = self.breaks.last_mut() {
                    match taken {
                        Some(taken) => {
                            for (mine, &theirs) in taken.types.iter_mut().zip(&self.now.types) {
                                *mine = self.types.unite(*mine, theirs);
                            }
                        }
                        None => *taken = Some(self.now.clone()),
                    }
                }
                self.now.dead = true;
            }
            NodeKind::Continue => {
                if self.breaks.is_empty() {
                    self.found("invalid-continue", at);
                }
                self.now.dead = true;
            }
            NodeKind::Yield => self.yields(&parts),
            _ => {
                self.value(at, ANY);
            }
        }
    }

    fn declaration(&mut self, parts: &[At], constant: bool) {
        let mut wanted = None;
        let mut fixed = false;
        let mut target = None;
        let mut value = None;
        for &part in parts {
            match self.kind(part) {
                NodeKind::Hint => wanted = Some(self.hint(part, self.class, self.member)),
                NodeKind::LocalTarget => target = Some(part),
                NodeKind::Modifier => fixed = true,
                _ => value = Some(part),
            }
        }
        let got = value.map(|value| {
            let reached = !self.now.dead;
            let mut got = self.value(value, wanted.unwrap_or(ANY));
            if got == VOID {
                self.found("no-value", value);
                got = ANY;
            }
            // What always throws or exits gives the local nothing, and nothing after it runs.
            if reached && got == NEVER {
                self.found("impossible-assignment", value);
                self.now.dead = true;
            }

            (value, got)
        });
        if let (Some(wanted), Some((value, got))) = (wanted, got) {
            self.take(got, wanted, value, "invalid-local-assignment-value", "invalid-local-assignment-value");
        }
        let origin = value.map_or(owned::Origin::Other, |value| self.origin(value));
        let from = value;
        let got = got.map_or(NEVER, |one| one.1);
        let held = match (wanted, from) {
            (None, Some(value)) => self.fixed_kind(value),
            _ => fixed::NOTHING,
        };
        let declared = wanted.unwrap_or(got);
        let Some(target) = target else {
            return;
        };
        let Some(&named) = self.parts(target).first() else {
            return;
        };
        if self.kind(named) == NodeKind::LocalUnpack {
            // Only a tuple unpacks.
            if let Some(value) = value
                && !matches!(declared, ANY | NEVER)
                && self.types.shape(declared) != Shape::Tuple
            {
                self.found("invalid-destructuring-source", value);
            }
            for (number, one) in self.parts(named).into_iter().enumerate() {
                let element = self.types.argument(declared, number);
                let called = self.name(one);
                self.declare(called, element, element);
                if constant {
                    self.fix(locals::Fixed::Const);
                }
            }
        } else {
            let called = self.name(named);
            let declared = match declared {
                TRUE | FALSE if self.declared_read && wanted.is_none() => BOOL,
                other => other,
            };
            // A value that doesn't go into the local leaves it at what it is declared as.
            let goes = value.is_some() && !self.declared_read && wanted.is_none_or(|wanted| self.fits(got, wanted));
            let now = if goes { got } else { declared };
            // A local written without a type takes one for its whole life, which its name answers.
            self.answer(named, declared);
            self.declare(called, declared, now);
            if let Some(from) = from
                && self.run(now) != now
                && let Some(local) = self.locals.last_mut()
            {
                local.unrun = Some(from);
            }
            if let Some(local) = self.locals.last_mut() {
                local.origin = origin;
                local.from = from;
                local.unknown = from.is_some() && self.missed == from;
                local.absent = from.is_some() && self.absent == from;
            }
            if let Some(last) = self.now.fixed.last_mut() {
                *last = held;
            }
            if !self.declared_read
                && let Some(number) = from.and_then(|from| self.integer(from))
                && let Some(range) = self.now.ranges.last_mut()
            {
                *range = (number, number);
            }
            if constant {
                self.fix(locals::Fixed::Const);
            }
            if !fixed
                && !constant
                && let Some(local) = self.locals.last_mut()
            {
                local.kept = Some(locals::Kept { read: false, change: None, lambdas: self.lambdas });
            }
        }
    }

    fn branch(&mut self, parts: &[At]) {
        let Some(&condition) = parts.first() else {
            return;
        };
        let reached = !self.now.dead;
        self.statement_condition(condition, false);
        if reached && self.now.dead {
            self.found("unevaluated-code", condition);
        }
        let lost_case = self.dead_else == Some(condition);
        // What a condition binds stays after the `if`, where only its true side gets there.
        let count = self.locals.len();
        let before = self.now.clone();
        let known = self.known.len();
        self.assume(condition, true);
        let mut otherwise = None;
        if let Some(body) = parts.get(1).and_then(|&body| self.parts(body).first().copied()) {
            for part in self.parts(body) {
                match self.kind(part) {
                    NodeKind::IfStatementBodyElseClause => otherwise = Some(part),
                    _ => self.statement(part),
                }
            }
        }
        let then = self.now.clone();
        self.restore(&before);
        self.known.truncate(known);
        self.assume(condition, false);
        self.now.dead |= lost_case && otherwise.is_some();
        if let Some(otherwise) = otherwise {
            for part in self.parts(otherwise) {
                self.statement(part);
            }
        }
        // What follows a dead `else` counts as reached, as today's check takes it.
        self.now.dead &= !lost_case;
        let always = self
            .report
            .found
            .iter()
            .any(|one| one.file == condition.file && one.row == condition.row && one.code == "redundant-condition");
        if let Some(otherwise) = otherwise.filter(|_| always || lost_case) {
            self.found("unreachable-else-clause", otherwise);
        }
        self.merge(&then);
        // What the condition says holds no further once both branches reach here.
        if !then.dead {
            self.known.truncate(known);
        }
        self.leave(count);
    }

    /// A loop of any kind: its condition, its own locals, its body.
    fn repeat(&mut self, at: At, parts: &[At]) {
        let count = self.locals.len();
        let known = self.known.len();
        // A local the loop assigns reads as declared from the loop's start.
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        for row in at.row + 1..end {
            let one = At { file: at.file, row };
            if matches!(self.kind(one), NodeKind::Assignment | NodeKind::UnaryPostfix) {
                if let Some(local) = self.parts(one).first().and_then(|&target| self.read(target)) {
                    self.now.types[local] = self.locals[local].declared;
                    self.assigned(local);
                    // A later turn sees what this assignment leaves.
                    if self.kind(one) == NodeKind::Assignment
                        && let Some(&value) = self.parts(one).get(2)
                    {
                        let origin = self.origin(value);
                        self.locals[local].origin = self.locals[local].origin.or(origin);
                    }
                }
            }
        }
        let mut condition = None;
        let mut body = None;
        let mut steps = Vec::new();
        for &part in parts {
            match self.kind(part) {
                NodeKind::LocalDeclaration => self.statement(part),
                NodeKind::ForOfTarget => {}
                NodeKind::ForBody | NodeKind::WhileBody | NodeKind::Block => body = Some(part),
                _ if self.kind(at) == NodeKind::ForOf => {
                    let reached = !self.now.dead;
                    let over = self.value(part, ANY);
                    if reached && self.now.dead {
                        self.found("unevaluated-code", part);
                    }
                    self.nullable(over, part, "possibly-null-iterator", "null-iterator");
                    let over = self.types.without(over, NULL);
                    let over = self.unfalse(over, part, "possibly-false-iterator", "false-iterator");
                    let element = if self.types.is_lost(over) { over } else { self.element(over, part) };
                    if let Some(target) = self.child(at, NodeKind::ForOfTarget) {
                        // `[k, v]` reads a map's keys, or unpacks each pair a list or a set holds.
                        if self.child(target, NodeKind::ForOfUnpackTarget).is_some()
                            && matches!(self.types.shape(over), Shape::List | Shape::Set)
                            && self.types.shape(element) != Shape::Tuple
                            && !self.types.is_any(element)
                        {
                            self.found("invalid-iterator", part);
                        }
                        self.targets(target, element);
                    }
                }
                NodeKind::Assignment | NodeKind::UnaryPostfix => steps.push(part),
                _ => condition = Some(part),
            }
        }
        if let Some(condition) = condition {
            // The body of a `do` runs before its condition is asked, so a `false` there leaves nothing out.
            if self.kind(at) == NodeKind::DoWhile && self.constant(condition) == Some(false) {
                self.value(condition, BOOL);
            } else {
                self.statement_condition(condition, true);
            }
        }
        let before = self.now.clone();
        if let Some(condition) = condition {
            self.assume(condition, true);
        }
        self.breaks.push(None);
        if let Some(body) = body {
            if self.kind(body) == NodeKind::Block {
                self.statement(body);
            } else {
                for part in self.parts(body) {
                    self.statement(part);
                }
            }
        }
        for step in steps {
            self.value(step, ANY);
        }
        let broken = self.breaks.pop().flatten();
        self.restore(&before);
        self.known.truncate(known);
        let endless = match condition {
            Some(one) => self.kind(one) == NodeKind::Literal && self.text(self.name(one)) == b"true",
            None => self.kind(at) == NodeKind::For,
        };
        match broken {
            Some(broken) => self.merge(&broken),
            None if endless => self.now.dead = true,
            None => {}
        }
        self.leave(count);
    }

    fn element(&mut self, over: TypeId, at: At) -> TypeId {
        match self.types.shape(over) {
            Shape::List | Shape::Set | Shape::Iterable => self.types.argument(over, 0),
            Shape::Map => {
                let both = [self.types.argument(over, 0), self.types.argument(over, 1)];

                self.types.make(Shape::Tuple, 0, &both)
            }
            Shape::Tuple => {
                let all = self.types.all[over as usize].arguments.clone();

                all.iter().fold(NEVER, |sum, &one| self.types.unite(sum, one))
            }
            Shape::Class => {
                let parents = self.above(over);
                let iterated = parents
                    .iter()
                    .find(|&&above| self.types.shape(above) == Shape::Iterable)
                    .or_else(|| parents.iter().find(|&&above| self.types.shape(above) == Shape::Class));
                if let Some(&above) = iterated {
                    return self.element(above, at);
                }
                // A plain PHP class may be `Traversable`, which its declaration says in another way.
                if self.sharp(self.types.all[over as usize].key) {
                    self.found("invalid-iterator", at);

                    return ANY;
                }

                self.unknown("an element of a class")
            }
            // Either of two lists is iterated, so an element is either's.
            Shape::Union => {
                let mut all = self.types.all[over as usize].arguments.to_vec();
                let held = all.len();
                all.retain(|&one| !self.uniterable(one));
                if all.is_empty() {
                    self.found("invalid-iterator", at);

                    return ANY;
                }
                if all.len() < held {
                    self.found("possibly-invalid-iterator", at);
                }

                all.iter().fold(NEVER, |sum, &one| {
                    let one = self.element(one, at);
                    self.types.unite(sum, one)
                })
            }
            _ if over == OBJECT || over == MIXED => {
                self.found("invalid-iterator", at);

                ANY
            }
            Shape::Int | Shape::Float | Shape::Bool | Shape::Null | Shape::Text => {
                self.found("invalid-iterator", at);

                ANY
            }
            _ => self.unknown("an element of another type"),
        }
    }

    /// Whether a value of `over` is surely nothing a loop runs over.
    fn uniterable(&mut self, over: TypeId) -> bool {
        match self.types.shape(over) {
            Shape::Int | Shape::Float | Shape::Bool | Shape::Null | Shape::Text => true,
            Shape::Class => {
                self.sharp(self.types.all[over as usize].key)
                    && !self
                        .above(over)
                        .iter()
                        .any(|&above| matches!(self.types.shape(above), Shape::Iterable | Shape::Class))
            }
            _ => false,
        }
    }

    fn targets(&mut self, target: At, element: TypeId) {
        let Some(&written) = self.parts(target).first() else {
            return;
        };
        if self.kind(written) == NodeKind::ForOfUnpackTarget {
            for (number, one) in self.parts(written).into_iter().enumerate() {
                let lost = self.types.is_lost(element);
                let part = if lost { element } else { self.types.argument(element, number) };
                self.target(one, part);
            }
        } else {
            self.target(written, element);
        }
    }

    /// Declares the loop's local `written`, which each turn gives a `value`, as the type written for it.
    fn target(&mut self, written: At, value: TypeId) {
        let Some(named) = self.child(written, NodeKind::LocalIdentifier) else {
            return;
        };
        let called = self.name(named);
        let declared = match self.child(written, NodeKind::Hint) {
            Some(hint) => {
                let declared = self.hint(hint, self.class, self.member);
                let code = "invalid-local-assignment-value";
                self.take(value, declared, named, code, code);
                declared
            }
            None => value,
        };
        self.declare(called, declared, declared);
        self.fix(locals::Fixed::Each);
    }

    // ---- expressions

    fn value(&mut self, at: At, wanted: TypeId) -> TypeId {
        let value = self.value_at(at, wanted);
        self.answer(at, value);
        if self.is_routes(value) {
            self.routes.push(at.row);
        }

        value
    }

    /// Gives the answers of `file` to `compile`, and keeps none.
    fn hand(&mut self, file: u32, compile: &mut Compile<'_>) {
        let Some(mut answers) = self.answers.remove(&file) else {
            return;
        };
        self.handed.insert(file);
        // A body checked again for a loop answers again.
        answers.targets.sort_unstable();
        answers.targets.dedup_by_key(|target| target.row);
        answers.tested.sort_unstable();
        answers.tested.dedup_by_key(|test| test.0);
        answers.only_null.sort_unstable();
        answers.only_null.dedup();
        answers.bounds.sort_unstable();
        answers.bounds.dedup_by_key(|bound| bound.0);
        compile(
            file,
            answers,
            &Classes {
                tables: self.tables,
                declarations: &self.declarations,
                types: &self.types,
                uses: self.values.listed(),
            },
        );
    }

    /// Keeps the type of the expression at `at`.
    fn answer(&mut self, at: At, value: TypeId) {
        // A file handed over holds its answers already, which another file's walk may type again.
        if self.handed.contains(&at.file) {
            return;
        }
        let rows = self.tables.files[at.file as usize].len();
        let types = &mut self.answers.entry(at.file).or_default().types;
        if types.is_empty() {
            types.resize(rows, NEVER);
        }
        types[at.row as usize] = value;
    }

    /// Keeps the member the call or access at `at` runs, read from a value of `of`.
    fn runs(&mut self, at: At, member: u32, of: TypeId) {
        if !self.handed.contains(&at.file) {
            self.answers.entry(at.file).or_default().targets.push(Target { row: at.row, member, of });
        }
    }

    fn value_at(&mut self, at: At, wanted: TypeId) -> TypeId {
        self.report.expressions += 1;
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Literal => match self.text(self.name(at)) {
                b"true" | b"false" => BOOL,
                b"null" => NULL,
                _ => ANY,
            },
            NodeKind::LiteralInteger => INT,
            NodeKind::LiteralFloat => FLOAT,
            NodeKind::LiteralString => TEXT,
            NodeKind::CompositeString => {
                let end = self.tables.files[at.file as usize][at.row as usize].end;
                let mut row = at.row + 1;
                while row < end {
                    let one = At { file: at.file, row };
                    if self.kind(one) == NodeKind::BracedExpressionStringPart {
                        for inner in self.parts(one) {
                            let held = self.value(inner, ANY);
                            // `typeof` names a class value, which a template shows as no text.
                            let class = self.kind(self.unwrapped(inner)) == NodeKind::TypeOf;
                            if class || !self.shown(held) {
                                self.found("invalid-operand", inner);
                            }
                        }
                        row = self.tables.files[at.file as usize][row as usize].end;
                    } else {
                        row += 1;
                    }
                }

                TEXT
            }
            NodeKind::ConstantAccess => {
                let full = parts.first().map_or(0, |&one| self.name(one));
                let short = self.short_name(full);
                if let Some(local) = self.local(short) {
                    self.locals[local].unrun = None;
                    self.set_read(local, true);
                    self.parallel_read(Some(local), self.now.types[local]);

                    return self.now.types[local];
                }
                if self.text(short) == b"this" {
                    if self.no_this {
                        self.found("undefined-variable", at);

                        return ANY;
                    }

                    return self.this;
                }
                // A class is no value of its own: `typeof` names one.
                if self.class_named(full, at).is_some() {
                    self.found("non-existent-constant", at);

                    return ANY;
                }
                if self.text(short).first().is_some_and(u8::is_ascii_uppercase) {
                    if let Some(&named) = parts.first() {
                        self.undeclared(named);
                    }

                    return self.unknown("a class the sources do not declare");
                }
                self.found("non-existent-constant", at);

                ANY
            }
            NodeKind::Parenthesized => parts.first().map_or(ANY, |&one| self.value(one, wanted)),
            NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess => self.property(at, &parts, wanted),
            NodeKind::MethodCall | NodeKind::NullSafeMethodCall => self.call(at, &parts, wanted),
            NodeKind::FunctionCall | NodeKind::NullSafeFunctionCall => self.function(at, &parts),
            NodeKind::Instantiation => self.instantiation(at, &parts, wanted),
            NodeKind::ArrayAccess if parts.len() == 2 => {
                let mut of = self.value(parts[0], ANY);
                let quiet = self.quiet == Some(at);
                if quiet {
                    self.quiet = Some(parts[0]);
                } else {
                    self.nullable(of, at, "possibly-null-array-access", "null-array-access");
                }
                let mut nullable = self.types.holds(of, NULL);
                of = self.types.without(of, NULL);
                // Plain PHP reads `null` out of `false`.
                let falsable = !quiet && self.falsable(of);
                if falsable {
                    of = self.unfalse(of, at, "possibly-false-array-access", "false-array-access");
                    nullable = true;
                }
                if of == MIXED {
                    self.value(parts[1], ANY);
                    let writes = self.writing == Some(at);
                    let code = if writes { "mixed-array-assignment" } else { "mixed-array-access" };
                    self.found(code, at);

                    return ANY;
                }
                if of == OBJECT {
                    self.value(parts[1], ANY);
                    self.found("possibly-invalid-array-access", at);

                    return ANY;
                }
                if self.types.shape(of) == Shape::Union && self.index_refused(of, at) {
                    self.value(parts[1], ANY);

                    return ANY;
                }
                if self.scalar(of) && of != TEXT {
                    self.value(parts[1], ANY);
                    let code = if nullable { "possibly-invalid-array-access" } else { "invalid-array-access" };
                    self.found(code, at);

                    return ANY;
                }
                let held = match self.types.shape(of) {
                    Shape::List => {
                        let index = self.value(parts[1], INT);
                        // Today's check holds a write to a list to no key.
                        if self.writing != Some(at) || self.compound {
                            self.take(index, INT, parts[1], "mismatched-array-index", "mismatched-array-index");
                        }

                        self.types.argument(of, 0)
                    }
                    Shape::Map => {
                        // A fixed key is refused as that, and no read of it is asked whether it is there.
                        let fixed = self.fixed_key(parts[1]);
                        let key = self.types.argument(of, 0);
                        let index = self.value(parts[1], key);
                        self.take(index, key, parts[1], "mismatched-array-index", "mismatched-array-index");
                        let held = self.types.argument(of, 1);
                        if quiet {
                            return self.types.unite(held, NULL);
                        }
                        if !fixed && !falsable && self.writing != Some(at) {
                            self.found("possibly-undefined-array-index", at);
                            // Today's check still finds a test against `null` redundant after a read of a
                            // property of `this`, and of no other map.
                            let holder = self.parts(parts[0]);
                            if !holder.first().is_some_and(|&one| self.is_this(one)) {
                                self.absent = Some(at);
                            }
                        }

                        held
                    }
                    Shape::Tuple if self.kind(parts[1]) == NodeKind::LiteralInteger => {
                        let number = std::str::from_utf8(self.text(self.name(parts[1])))
                            .ok()
                            .and_then(|n| n.parse::<usize>().ok());
                        if !quiet && number.is_some_and(|number| number >= self.types.all[of as usize].arguments.len())
                        {
                            self.found("undefined-int-array-index", at);
                        }

                        number.map_or(ANY, |number| self.types.argument(of, number))
                    }
                    Shape::Tuple => {
                        let index = self.value(parts[1], INT);
                        self.take(index, INT, parts[1], "mismatched-array-index", "mismatched-array-index");
                        let all = self.types.all[of as usize].arguments.clone();

                        all.iter().fold(NEVER, |sum, &one| self.types.unite(sum, one))
                    }
                    Shape::Text => {
                        let index = self.value(parts[1], INT);
                        // A key that is no number is no position in a text at all.
                        let code = if self.fits(index, INT) || self.types.holds(index, NULL) {
                            "mismatched-array-index"
                        } else {
                            "invalid-array-index"
                        };
                        self.take(index, INT, parts[1], code, "mismatched-array-index");

                        TEXT
                    }
                    // A class is indexed through its indexer, spec section 20.
                    Shape::Class => {
                        let this = self.tables.names.intern(b"this");
                        self.value(parts[1], ANY);
                        let Some((member, given)) = self.find(of, this) else {
                            let class = self.types.all[of as usize].key;
                            // A plain class may be indexed by an interface of PHP's, which names no indexer.
                            let declared = self.declarations.classes[class as usize].at.file as usize;
                            if declared < self.tables.files.len() && !self.open(class) {
                                self.found("invalid-array-access", at);
                                if !nullable {
                                    self.found("invalid-array-index", parts[1]);
                                }

                                return ANY;
                            }

                            return self.unknown("an index of another type");
                        };
                        let held = self.value_of(member);

                        self.apply(held, &given)
                    }
                    _ => {
                        self.value(parts[1], ANY);

                        self.unknown("an index of another type")
                    }
                };

                if falsable { self.types.unite(held, NULL) } else { held }
            }
            NodeKind::Array => self.array(at, &parts, wanted),
            NodeKind::Binary => self.binary(at, &parts, wanted),
            NodeKind::UnaryPrefix if parts.len() == 2 => {
                let operator = self.text(self.name(parts[0])).to_vec();
                let value = self.value(parts[1], ANY);
                match operator.as_slice() {
                    b"await" => {
                        if !self.waits {
                            self.found("await-outside-async", at);
                        }
                        let done = self.run(value);
                        // An `Async` behind `?.` may be no `Async` at all.
                        if done == value && !self.types.is_any(value) || done != value && self.types.holds(value, NULL)
                        {
                            self.found("await-of-value", at);
                        }
                        if let Some(local) = self.read(parts[1]) {
                            if self.now.ran[local] {
                                self.found("async-awaited-twice", at);
                            }
                            self.now.ran[local] = true;
                        }

                        done
                    }
                    b"(string)" => {
                        if matches!(
                            self.types.shape(value),
                            Shape::List | Shape::Map | Shape::Set | Shape::Tuple | Shape::Class
                        ) || self.untyped(value)
                        {
                            self.found("invalid-operand", parts[1]);
                        }

                        TEXT
                    }
                    b"(int)" | b"(float)" => {
                        let number = self.types.unite(INT, FLOAT);
                        if !matches!(value, ANY | NEVER) && (self.untyped(value) || !self.fits(value, number)) {
                            self.found("invalid-operand", parts[1]);
                        }

                        if self.text(self.name(parts[0])) == b"(int)" { INT } else { FLOAT }
                    }
                    b"(bool)" => BOOL,
                    b"(array)" | b"(object)" => ANY,
                    b"!" => {
                        if !self.fits(value, BOOL) || self.untyped(value) {
                            self.found("invalid-operand", parts[1]);
                        }

                        BOOL
                    }
                    b"-" | b"++" | b"--" => {
                        if self.untyped(value) {
                            self.found("mixed-operand", at);
                        } else if value == TEXT || self.types.holds(value, TEXT) {
                            self.found("possibly-invalid-operand", at);
                        } else if !matches!(value, INT | FLOAT) && !self.types.is_any(value) {
                            self.found("invalid-operand", at);
                        }

                        value
                    }
                    _ => value,
                }
            }
            NodeKind::UnaryPostfix => {
                let value = parts.first().map_or(ANY, |&one| self.value(one, ANY));
                if let Some(&one) = parts.first() {
                    self.parallel_write(one);
                    self.frozen_write(one);
                    self.counted(one);
                    if let Some(local) = self.read(one) {
                        self.assigns(local, one);
                    } else if let Some(local) = self.index_root(one) {
                        self.changes_collection(local, one);
                    }
                }
                match parts.first().and_then(|&one| self.read(one)) {
                    Some(local) => self.assigned(local),
                    None => {
                        if let Some(&holder) = parts.first().and_then(|&one| self.parts(one).first().copied()).as_ref()
                        {
                            self.change(holder);
                        }
                    }
                }
                if !matches!(value, INT | FLOAT) && !self.types.is_any(value) {
                    self.found("invalid-operand", at);
                }

                value
            }
            NodeKind::Conditional if parts.len() == 3 => {
                self.condition(parts[0]);
                let before = self.now.clone();
                let known = self.known.len();
                self.assume(parts[0], true);
                let then = self.value(parts[1], wanted);
                let after = self.now.clone();
                self.restore(&before);
                self.known.truncate(known);
                self.assume(parts[0], false);
                let otherwise = self.value(parts[2], wanted);
                self.known.truncate(known);
                self.merge(&after);

                self.types.unite(then, otherwise)
            }
            NodeKind::Is if parts.len() == 2 => {
                // A pattern tests a missing key as it tests `null`.
                self.quiet = Some(parts[0]);
                let tested = self.value(parts[0], ANY);
                self.quiet = None;
                let pattern = parts[1];
                self.compared_reads(pattern);
                self.tests(pattern, tested);
                let bound = self.locals.len();
                self.bind(pattern);
                for local in &mut self.locals[bound..] {
                    local.tested = Some(parts[0]);
                }
                if self.null_pattern(pattern) {
                    self.never_null(at, tested, "impossible-type-comparison");
                }
                // A condition that is all of an `is` is refused where the condition is.
                let mut written = pattern;
                while self.kind(written) == NodeKind::Pattern
                    && let Some(&inner) = self.parts(written).first()
                {
                    written = inner;
                }
                if self.condition_at != Some(at)
                    && self.kind(written) == NodeKind::TypePattern
                    && let Some(hint) = self.child(written, NodeKind::Hint)
                    && self.case(hint).is_none()
                {
                    let wanted = self.hint(hint, self.class, self.member);
                    if self.always_is(tested, wanted) {
                        self.found_once("redundant-type-comparison", at);
                    }
                    if self.never_both(tested, wanted) {
                        self.found_once("impossible-type-comparison", at);
                        self.never = Some(at);
                    }
                }

                BOOL
            }
            NodeKind::As if parts.len() == 2 => {
                let of = self.value(parts[0], ANY);
                let wanted = self.hint(parts[1], self.class, self.member);
                self.test(parts[1], of);
                self.cast(at, of, wanted)
            }
            NodeKind::Assignment if parts.len() == 3 => self.assignment(&parts),
            // A copy takes each value it names as a write to the property of its name.
            NodeKind::With if !parts.is_empty() => {
                let of = self.value(parts[0], ANY);
                let class = (self.types.shape(of) == Shape::Class).then(|| self.types.all[of as usize].key);
                let cased = class.is_some_and(|class| {
                    matches!(self.declarations.classes[class as usize].kind, NodeKind::Enum | NodeKind::EnumCase)
                });
                if cased {
                    self.found("invalid-operand", parts[0]);
                }
                self.initializer(at, of, &Given::new());

                of
            }
            NodeKind::Throw => {
                for one in parts {
                    let thrown = self.value(one, ANY);
                    if !self.throwable(thrown) {
                        self.found("invalid-throw", one);
                    }
                }

                NEVER
            }
            NodeKind::ArrowFunction | NodeKind::Closure => {
                let asynchronous = self.text(self.name(at)) == b"async";

                self.lambda(&parts, wanted, asynchronous)
            }
            NodeKind::PatternMatch => {
                let Some((&matched, arms)) = parts.split_first() else {
                    return ANY;
                };
                let of = self.value(matched, ANY);
                for &arm in arms {
                    self.selected_by_text(arm, matched, of);
                }
                self.exhaustive(at, matched, of, arms);
                if self.missed == Some(matched) || self.read(matched).is_some_and(|local| self.locals[local].unknown) {
                    self.after_one_case(at, arms);
                }
                let lone = arms.iter().all(|&arm| {
                    self.parts(arm).iter().all(|&inner| self.kind(inner) == NodeKind::PatternMatchDefaultArm)
                });
                if lone && !arms.is_empty() {
                    self.found("match-expression-only-default-arm", at);
                }
                let before = self.now.clone();
                let mut all = NEVER;
                // What each arm that finishes leaves, so the code after knows what any of them does.
                let mut finished = Vec::new();
                for &arm in arms {
                    for inner in self.parts(arm) {
                        self.restore(&before);
                        let count = self.locals.len();
                        for part in self.parts(inner) {
                            if self.kind(part) == NodeKind::Pattern {
                                self.compared_reads(part);
                                self.tested(part);
                                self.tests(part, of);
                                self.bind(part);
                            }
                            if self.kind(part) == NodeKind::PatternMatchArmBody {
                                for body in self.parts(part) {
                                    let value = self.value(body, wanted);
                                    all = self.types.unite(all, value);
                                }
                            }
                        }
                        self.leave(count);
                        if !self.now.dead {
                            finished.push(self.now.clone());
                        }
                    }
                }
                self.restore(&before);
                if let Some((first, rest)) = finished.split_first() {
                    self.restore(first);
                    for one in rest {
                        self.merge(one);
                    }
                } else if !arms.is_empty() {
                    self.now.dead = true;
                }

                all
            }
            // The block of a `match` arm, whose statements are checked as any are.
            NodeKind::Block => {
                self.statement(at);

                VOID
            }
            // A `yield` is a statement in PHP#, so it has no value.
            NodeKind::Yield => {
                self.yields(&parts);

                VOID
            }
            // `typeof(X)` is the class value of `X`, and its name wherever text is asked for.
            NodeKind::TypeOf => {
                let written = self.type_of(at);
                self.leaves(at, written);
                let asked = self.types.without(wanted, NULL);
                let class = matches!(self.types.shape(asked), Shape::Class | Shape::Parameter)
                    .then(|| self.prelude(b"Sharp\\Class"))
                    .flatten();

                class.map_or(TEXT, |class| self.types.make(Shape::Class, class, &[written]))
            }
            _ => {
                for one in parts {
                    self.value(one, ANY);
                }

                self.unknown("another node")
            }
        }
    }

    fn assignment(&mut self, parts: &[At]) -> TypeId {
        let &[target, operator, value] = parts else {
            return ANY;
        };
        let operator = self.text(self.name(operator)).to_vec();
        if self.writes_no_local(target) {
            self.value(value, ANY);

            return ANY;
        }
        let indexed = self.index_root(target).map(|local| (local, self.was_read(local)));
        if let Some((local, _)) = indexed {
            self.changes_collection(local, target);
        }
        let (wanted, local) = match self.read(target) {
            Some(local) => {
                self.assigns(local, target);
                self.now.ran[local] = false;

                (self.locals[local].declared, Some(local))
            }
            None => {
                self.writing = Some(target);
                self.wrote_static = false;
                self.compound = operator.as_slice() != b"=";
                let wanted = self.value(target, ANY);
                self.writing = None;

                (wanted, None)
            }
        };
        if let Some((local, read)) = indexed {
            if operator == b"=" {
                self.set_read(local, read);
                self.changed(local, target);
            }
        }
        if local.is_none()
            && let Some(&holder) = self.parts(target).first()
        {
            self.change(holder);
        }
        self.parallel_write(target);
        if let Some(local) = local {
            let origin = self.origin(value);
            self.locals[local].origin = self.locals[local].origin.or(origin);
        }
        if self.kind(target) == NodeKind::ArrayAccess {
            self.frozen_write(target);
        } else if self.of_struct(target) {
            self.found("invalid-property-write", target);
        }
        // `??=` writes the same value on each run.
        let counts = match operator.as_slice() {
            b"=" => self.countable(target) && self.made_from(value, target, &mut Vec::new()),
            b"??=" => false,
            _ => true,
        };
        if counts {
            self.counted(target);
        }
        let into_static = local.is_none() && self.wrote_static;
        if operator.as_slice() == b"??=" {
            let held = local.map_or(wanted, |local| self.now.types[local]);
            self.coalesced(target, target, held);
        }
        let got = self.value(value, wanted);
        if local.is_none() && self.kind(target) == NodeKind::PropertyAccess {
            self.machine_write(target, value, wanted);
        }
        if into_static && self.holds_effect_object(got) {
            self.found("effect-object-in-static", value);
        }
        // An element written into a property changes the property's value.
        let mut base = target;
        while self.kind(base) == NodeKind::ArrayAccess
            && let Some(&holder) = self.parts(base).first()
        {
            base = holder;
        }
        let code = if self.kind(base) == NodeKind::PropertyAccess {
            "invalid-property-assignment-value"
        } else {
            "invalid-local-assignment-value"
        };
        // What a call returns is no place to write.
        if matches!(self.kind(target), NodeKind::MethodCall | NodeKind::NullSafeMethodCall) {
            self.found("invalid-assignment", target);
        }
        match operator.as_slice() {
            b"=" | b"??=" if matches!(self.kind(target), NodeKind::MethodCall | NodeKind::NullSafeMethodCall) => {}
            b"=" | b"??=" => self.take(got, wanted, value, code, code),
            _ => {
                let current = local.map_or(wanted, |local| self.now.types[local]);
                let both = self.types.unite(current, got);
                self.nullable(both, value, "possibly-null-operand", "null-operand");
            }
        }
        if let Some(local) = local {
            if operator == b"=" {
                self.now.types[local] = if !self.declared_read && self.fits(got, wanted) { got } else { wanted };
                self.now.fixed[local] = self.fixed_kind(value);
            }
            self.assigned(local);
            if operator == b"=" {
                self.changed(local, target);
            } else {
                self.set_read(local, true);
            }
        }

        got
    }

    fn binary(&mut self, at: At, parts: &[At], wanted: TypeId) -> TypeId {
        let &[first, operator, second] = parts else {
            return ANY;
        };
        let operator = self.text(self.name(operator)).to_vec();
        match operator.as_slice() {
            b"&&" | b"||" => {
                // Today's check takes what a missing method gives to be no string of two it is asked to be one of.
                if operator == b"||"
                    && let Some(local) = self.literal_compared(first)
                    && self.literal_compared(second) == Some(local)
                    && self.types.is_uncalled(self.now.types[local])
                {
                    self.found_once("impossible-type-comparison", first);
                }
                let left = self.condition(first);
                // Asked before the operand narrows what it tests.
                let decided = left == TRUE || left == FALSE || self.constant(first).is_some();
                let before = self.now.clone();
                let known = self.known.len();
                self.assume(first, operator == b"&&");
                let reported = self.report.found.len();
                let right = self.condition(second);
                // An operand whose result is known, by itself or by the one before it, leaves the operator nothing
                // to do.
                let after = self.report.found.split_off(reported);
                // What the second operand can only give, the whole gives.
                let gives = if operator == b"&&" { "impossible-condition" } else { "redundant-condition" };
                let settled = after.iter().any(|one| one.row == second.row && one.code == gives);
                let mut useless = decided || right == TRUE || right == FALSE || self.constant(second).is_some();
                for one in after {
                    if one.row == second.row && matches!(one.code, "redundant-condition" | "impossible-condition") {
                        useless = true;
                    } else {
                        self.report.found.push(one);
                    }
                }
                if useless {
                    self.found_once("redundant-logical-operation", at);
                }
                self.restore(&before);
                self.known.truncate(known);

                if settled && self.condition_at == Some(at) {
                    self.found(gives, at);
                }

                BOOL
            }
            b"==" | b"!=" | b"===" | b"!==" => {
                // `===` compares identity and tells the same of its operands.
                let equals = operator.starts_with(b"==");
                let left = self.value(first, ANY);
                let left = self.needed(left, first);
                let right = self.value(second, ANY);
                let right = self.needed(right, second);
                self.compared(at, left, b"==");
                if self.missed == Some(first) && equals && self.case_named(second).is_some() {
                    self.dead_else = Some(at);
                }
                let written = matches!(self.kind(second), NodeKind::Literal | NodeKind::LiteralString);
                if self.read(first).is_some_and(|local| self.locals[local].unknown && self.now.types[local] == NEVER)
                    && (written || self.case_named(second).is_some())
                {
                    self.found_once("redundant-comparison", at);
                    self.never = Some(at);
                }
                // An object is compared by its class's operator alone, and `null` by every object.
                if operator.len() == 2
                    && left != NULL
                    && right != NULL
                    && (self.lacks(left, b"==") || self.lacks(right, b"=="))
                {
                    self.found("invalid-operand", at);
                }
                self.compares_written(at, first, &operator, second);
                let null = |checker: &Self, one: At| checker.text(checker.name(one)) == b"null";
                // What no local holds is tested by its type alone, which no condition above narrows.
                let tested = match (null(self, first), null(self, second)) {
                    (false, true) => Some((first, left)),
                    (true, false) => Some((second, right)),
                    _ => None,
                };
                if let Some((value, of)) = tested
                    && self.condition_at == Some(at)
                    && self.read(value).is_none()
                    && !matches!(of, NEVER | VOID)
                    && !self.types.is_any(of)
                    && !self.untyped(of)
                    && !self.types.holds(of, NULL)
                {
                    self.found_once("redundant-comparison", at);
                    let code = if equals { "impossible-condition" } else { "redundant-condition" };
                    self.found(code, at);
                }
                if equals {
                    if null(self, second) {
                        self.never_null(at, left, "impossible-null-type-comparison");
                    } else if null(self, first) {
                        self.never_null(at, right, "impossible-null-type-comparison");
                    }
                }
                self.selects(at, (first, left), (second, right));

                BOOL
            }
            b"??" => {
                self.quiet = Some(first);
                let left = self.value(first, wanted);
                self.quiet = None;
                self.coalesced(at, first, left);
                let left = self.types.without(left, NULL);
                let right = self.value(second, if self.types.is_any(wanted) { left } else { wanted });
                self.one_of(at);
                // What never comes back leaves the left side only where it held a value.
                if right == NEVER
                    && let Some(local) = self.read(first)
                {
                    self.now.types[local] = self.types.without(self.now.types[local], NULL);
                }

                self.types.unite(left, right)
            }
            _ => {
                let left = self.value(first, ANY);
                let left = self.needed(left, first);
                let right = self.value(second, ANY);
                let right = self.needed(right, second);
                let compares = matches!(operator.as_slice(), b"<" | b">" | b"<=" | b">=" | b"<=>");
                let held = [left, right].map(|of| self.types.without(of, NULL));
                let [first_class, second_class] = held.map(|of| self.types.shape(of) == Shape::Class);
                if (self.untyped(left) || self.untyped(right)) && operator != b"<=>" {
                    let joins = operator == b"+" && (left == TEXT || right == TEXT);
                    self.found(if joins { "invalid-operand" } else { "mixed-operand" }, at);

                    return MIXED;
                }
                if compares && operator != b"<=>" {
                    self.compares_written(at, first, &operator, second);
                }
                if compares && first_class {
                    self.compared(at, left, b"<=>");
                }
                let unordered = first_class && self.lacks(held[0], b"<=>");
                let failed = |of| of == FALSE || self.falsable(of);
                let number = |of| matches!(of, INT | FLOAT);
                let mixed = held[0] == TEXT && number(held[1]) || held[1] == TEXT && number(held[0]);
                if compares && (failed(left) || failed(right) || first_class != second_class || mixed || unordered) {
                    self.found("invalid-operand", at);

                    return ANY;
                }
                if self.types.holds(left, NULL) || self.types.holds(right, NULL) {
                    let both = self.types.unite(left, right);
                    let lone = if left == NULL { NULL } else { both };
                    self.nullable(lone, at, "possibly-null-operand", "null-operand");

                    return ANY;
                }
                if matches!(operator.as_slice(), b"<" | b">" | b"<=" | b">=") {
                    return BOOL;
                }
                // A number that may be `false` is refused as one, and what else isn't a number as an operand.
                let numeric = [left, right].map(|of| matches!(self.types.without(of, FALSE), INT | FLOAT | NEVER));
                if numeric == [true, true] && operator != b"<=>" {
                    let both = self.types.unite(left, right);
                    if self.falsable(left) || self.falsable(right) {
                        self.found("possibly-false-operand", at);

                        return ANY;
                    }
                    if both == FALSE {
                        self.found("false-operand", at);

                        return ANY;
                    }
                }
                let zero = self.kind(second) == NodeKind::LiteralInteger && self.text(self.name(second)) == b"0";
                if zero && matches!(operator.as_slice(), b"/" | b"%") {
                    self.found("invalid-operand", second);

                    return NEVER;
                }
                if operator == b"<=>" {
                    return INT;
                }
                match (left, right) {
                    (INT, INT) => INT,
                    (INT | FLOAT, INT | FLOAT) => FLOAT,
                    (TEXT, TEXT) if operator == b"+" => TEXT,
                    (MIXED, _) | (_, MIXED) => MIXED,
                    (one, other) if self.types.is_any(one) || self.types.is_any(other) => ANY,
                    _ if self.types.shape(left) == Shape::Class => {
                        let called = self.tables.names.intern(&operator);
                        let Some((member, given)) = self.find(left, called) else {
                            if self.lacks(left, &operator) {
                                self.found("invalid-operand", at);

                                return ANY;
                            }

                            return self.unknown("a class's operator");
                        };
                        let start = self.effects.made.len();
                        self.ran(at, false, member | effects::TAKES_OTHER, start);
                        let value = self.value_of(member);

                        self.apply(value, &given)
                    }
                    _ => {
                        self.found("invalid-operand", at);

                        ANY
                    }
                }
            }
        }
    }

    fn array(&mut self, at: At, parts: &[At], wanted: TypeId) -> TypeId {
        let wanted = self.types.without(wanted, NULL);
        let shape = self.types.shape(wanted);
        if shape == Shape::Tuple {
            let all: Vec<TypeId> = parts
                .iter()
                .enumerate()
                .map(|(number, &one)| {
                    let asked = self.types.argument(wanted, number);
                    self.parts(one)
                        .first()
                        .copied()
                        .and_then(|element| self.parts(element).first().copied())
                        .map_or(ANY, |value| self.value(value, asked))
                })
                .collect();

            return self.types.make(Shape::Tuple, 0, &all);
        }
        let (mut keys, mut values) = (NEVER, NEVER);
        let asked_key = if shape == Shape::Map { self.types.argument(wanted, 0) } else { ANY };
        let asked_value = match shape {
            Shape::Map => self.types.argument(wanted, 1),
            Shape::List | Shape::Set | Shape::Iterable => self.types.argument(wanted, 0),
            _ => ANY,
        };
        let mut keyed = false;
        // A spread of what nothing declares leaves the elements `Any?`, whatever else the literal holds.
        let mut spread_lost = false;
        let mut elements = Vec::new();
        // Each key the code writes, and the place a value without one takes.
        let mut written_keys: Vec<Vec<u8>> = Vec::new();
        let mut place = 0i64;
        for &one in parts {
            let Some(&element) = self.parts(one).first() else {
                continue;
            };
            let inner = self.parts(element);
            match (self.kind(element), inner.as_slice()) {
                (NodeKind::KeyValueArrayElement, &[key, value]) => {
                    keyed = true;
                    let written = self.unwrapped(key);
                    if matches!(
                        self.kind(written),
                        NodeKind::Literal | NodeKind::LiteralString | NodeKind::LiteralInteger
                    ) {
                        let text = self.text(self.name(written));
                        let text = text.strip_prefix(b"\"").and_then(|one| one.strip_suffix(b"\"")).unwrap_or(text);
                        let text = text.to_vec();
                        if written_keys.contains(&text) {
                            self.found("duplicate-array-key", key);
                        }
                        if let Some(number) = self.integer(written) {
                            place = place.max(number + 1);
                        }
                        written_keys.push(text);
                    }
                    let key_at = key;
                    let key = self.value(key, asked_key);
                    if !self.keys(key) {
                        self.found("invalid-array-element-key", key_at);
                    }
                    let value = self.value(value, asked_value);
                    keys = self.types.unite(keys, key);
                    values = self.types.unite(values, value);
                }
                (NodeKind::VariadicArrayElement, &[spread]) => {
                    let spread_at = spread;
                    let spread = self.value(spread, wanted);
                    // What nothing declares holds no element to spread.
                    let lost = self.types.is_lost(spread);
                    spread_lost |= lost;
                    if lost || self.scalar(spread) {
                        self.found("invalid-array-element", spread_at);
                    }
                    let held = if self.types.shape(spread) == Shape::Map {
                        keyed = true;
                        let key = self.types.argument(spread, 0);
                        keys = self.types.unite(keys, key);
                        self.types.argument(spread, 1)
                    } else if lost {
                        MIXED
                    } else {
                        self.types.argument(spread, 0)
                    };
                    values = self.types.unite(values, held);
                }
                (_, &[value]) => {
                    written_keys.push(place.to_string().into_bytes());
                    place += 1;
                    let value = self.value(value, asked_value);
                    elements.push(value);
                    values = self.types.unite(values, value);
                }
                _ => {}
            }
        }
        // A literal of several types that nothing asks a type of is a tuple of them.
        if spread_lost {
            values = MIXED;
        }
        if !keyed && self.types.is_any(wanted) && self.types.shape(values) == Shape::Union {
            let all: Vec<TypeId> = elements;

            return self.types.make(Shape::Tuple, 0, &all);
        }
        // A type parameter no argument has given yet takes what the literal holds.
        let open = self.types.shape(asked_value) == Shape::Parameter && values != NEVER;
        // A function type keeps what its values run, which judges them where the literal goes.
        let function = self.types.shape(asked_value) == Shape::Function;
        if !self.types.is_any(asked_value) && !open && !function && self.fits(values, asked_value) {
            values = asked_value;
        }
        // A Map takes no value without its key. A list still goes where the keys asked for are its places.
        let unkeyed = shape == Shape::Map && !elements.is_empty() && !self.plain_arguments;
        if unkeyed {
            self.found("invalid-array-element", at);
        }
        if keyed || shape == Shape::Map && (!unkeyed || self.fits(INT, asked_key)) {
            if !self.types.is_any(asked_key) && self.fits(keys, asked_key) {
                keys = asked_key;
            }

            return self.types.make(Shape::Map, 0, &[keys, values]);
        }

        self.types.make(if shape == Shape::Set { Shape::Set } else { Shape::List }, 0, &[values])
    }

    /// The class the row before a `.` names, when it names one rather than a value.
    /// Whether `at` writes `super`, which the syntax keeps as its keyword.
    fn is_super(&self, at: At) -> bool {
        self.kind(at) == NodeKind::Keyword && self.text(self.name(at)) == b"super"
    }

    fn static_target(&mut self, at: At) -> Option<TypeId> {
        // `super.name` names the member of the class this one extends.
        if self.is_super(at) {
            let parent = self.above(self.this).into_iter().find(|&above| {
                self.types.shape(above) == Shape::Class
                    && self.declarations.classes[self.types.all[above as usize].key as usize].kind == NodeKind::Class
            });
            if parent.is_none() {
                self.found_once("invalid-parent-type", at);
            }

            return parent;
        }
        if self.kind(at) == NodeKind::GenericClass {
            let named = *self.parts(at).first()?;
            let full = match self.kind(named) {
                NodeKind::ConstantAccess => self.name(*self.parts(named).first()?),
                _ => self.name(named),
            };
            let class = self.class_named(full, named)?;

            return Some(self.instance(class));
        }
        if self.kind(at) != NodeKind::ConstantAccess {
            return None;
        }
        let full = self.parts(at).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(full);
        if self.local(short).is_some() || self.text(short) == b"this" {
            return None;
        }
        match self.text(short) {
            b"string" => return Some(TEXT),
            b"int" => return Some(INT),
            b"float" => return Some(FLOAT),
            _ => {}
        }
        let collection = match self.text(short) {
            b"List" => Some(Shape::List),
            b"Map" => Some(Shape::Map),
            b"Set" => Some(Shape::Set),
            _ => None,
        };
        if let Some(shape) = collection {
            return Some(self.types.make(shape, 0, &[]));
        }
        if let Some(&named) = self.parts(at).first()
            && let Some((_, parameter)) = self.parameter_class(short, named)
        {
            return Some(parameter);
        }
        let class = self.class_named(full, at)?;

        Some(self.instance(class))
    }

    /// The member `called` of `of`, with the type arguments `of` gives it.
    fn find(&mut self, of: TypeId, called: Name) -> Option<(u32, Given)> {
        match self.types.shape(of) {
            Shape::Class => {}
            // A value of a type parameter has the members its bound has.
            Shape::Parameter => return self.bound_of(of).and_then(|bound| self.find(bound, called)),
            // A value of one class or another has the member both give the same type.
            Shape::Union => {
                let mut one_of = self.types.all[of as usize].arguments.clone().into_iter();
                let first = self.find(one_of.next()?, called)?;
                let value = self.value_of(first.0);

                return one_of
                    .all(|one| self.find(one, called).is_some_and(|other| self.value_of(other.0) == value))
                    .then_some(first);
            }
            _ => return None,
        }
        let class = self.types.all[of as usize].key;
        let member = self.declarations.classes[class as usize].members.get(&called).copied();
        if let Some(member) = member.or_else(|| self.outside_member(class, called)) {
            // A call the access rules refuse is no use.
            let found = &self.declarations.members[member as usize];
            if found.private && self.shares(found.class) {
                self.uses.push(access::Use { member, from: self.member, write: false });
            }
            let mut given = Given::new();
            self.own(of, &mut given);

            return Some((member, given));
        }

        self.above(of).into_iter().find_map(|above| self.find(above, called))
    }

    /// Refuses at `at` each value of the union `of` that has no `called`, with `missing` for a class that lacks it
    /// and `scalar` for what has no members. Returns whether it refused one.
    fn arms_lack(&mut self, of: TypeId, called: Name, at: At, missing: &'static str, scalar: &'static str) -> bool {
        if self.types.shape(of) != Shape::Union {
            return false;
        }
        let mut codes = Vec::new();
        for arm in self.types.all[of as usize].arguments.clone() {
            let shape = self.types.shape(arm);
            if shape == Shape::Class {
                let class = self.types.all[arm as usize].key;
                let declared = self.sharp(class)
                    && !self.open(class)
                    && self.declarations.classes[class as usize].kind == NodeKind::Class;
                if declared && self.find(arm, called).or_else(|| self.extension(arm, called)).is_none() {
                    codes.push(missing);
                }
            } else if self.scalar(arm) || matches!(shape, Shape::List | Shape::Map | Shape::Set) {
                codes.push(scalar);
            }
        }
        for &code in &codes {
            self.found(code, at);
        }

        !codes.is_empty()
    }

    fn extension(&mut self, of: TypeId, called: Name) -> Option<(u32, Given)> {
        // A readonly value has the same members, and refuses some of them.
        let of = self.thaw(of);
        if self.types.is_any(of) {
            return None;
        }
        let candidates = self.declarations.extensions.get(&called)?.clone();
        let mut chosen: Option<(u32, Given)> = None;
        for member in candidates {
            let owner = &self.declarations.members[member as usize];
            let (receiver, class) = (owner.extends(), owner.class);
            let Some(receiver) = receiver else {
                continue;
            };
            let receiver = self.hint(receiver, class, member);
            let mut given = Given::new();
            self.learn(receiver, of, &mut given);
            let taken = self.apply(receiver, &given);
            // A collection named by itself has no element types yet, so its shape alone picks the member.
            let bare =
                self.types.all[of as usize].arguments.is_empty() && self.types.shape(of) == self.types.shape(taken);
            if bare || self.fits(of, taken) {
                let same = self.types.shape(of) == self.types.shape(taken);
                if same || chosen.is_none() {
                    chosen = Some((member, given));
                }
                if same {
                    break;
                }
            }
        }

        chosen
    }

    /// Whether a `?.` somewhere in the chain can leave the whole of it null.
    fn skips(&self, at: At) -> bool {
        match self.kind(at) {
            NodeKind::NullSafePropertyAccess | NodeKind::NullSafeMethodCall => true,
            NodeKind::PropertyAccess | NodeKind::MethodCall => {
                self.parts(at).first().is_some_and(|&before| self.skips(before))
            }
            _ => false,
        }
    }

    /// The type of the member at `at`, which holds null where a `?.` of its chain can leave it.
    fn left_by_chain(&mut self, at: At, value: TypeId, optional: bool) -> TypeId {
        if !optional {
            return value;
        }
        if !self.types.holds(value, NULL) {
            self.shortened = Some(at);
        }

        self.types.unite(value, NULL)
    }

    /// What `as` at `at` gives of a value of `of`: the value itself when each is a `wanted`, and else null where it is
    /// none.
    fn cast(&mut self, at: At, of: TypeId, wanted: TypeId) -> TypeId {
        if self.never_both(of, wanted) {
            self.found("impossible-type-comparison", at);
        }
        if self.types.holds(of, NULL) || !self.always_is(of, wanted) {
            return self.types.unite(wanted, NULL);
        }
        self.found("redundant-type-comparison", at);

        wanted
    }

    /// Whether a value of `of` can be thrown.
    /// Whether a caller of `member` must use what it gives.
    fn must_use(&mut self, member: u32) -> bool {
        if self.must_use.contains(&member) {
            return true;
        }
        self.declarations.members[member as usize].attributes().to_vec().into_iter().any(|at| {
            let Some(&written) = self.parts(at).first() else {
                return false;
            };
            let full = self.name(written);
            let short = self.short_name(full);
            let full = self.declarations.imports.get(&(at.file, short)).copied().unwrap_or(full);

            self.text(full) == b"NoDiscard"
        })
    }

    /// Whether every value of `of` is an object of the class or interface `name`.
    fn is_a(&mut self, of: TypeId, name: &[u8]) -> bool {
        match self.types.shape(of) {
            Shape::Union => self.types.all[of as usize].arguments.clone().into_iter().all(|one| self.is_a(one, name)),
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                let mut all = self.ancestors(class);
                all.push(class);

                all.into_iter().any(|one| self.text(self.declarations.classes[one as usize].name) == name)
            }
            _ => false,
        }
    }

    /// Whether a `Map` is keyed by a value of `of`, which an object is only when it says how it compares.
    fn keys(&mut self, of: TypeId) -> bool {
        match self.types.shape(of) {
            Shape::Function => false,
            Shape::Union => self.types.all[of as usize].arguments.clone().into_iter().all(|one| self.keys(one)),
            Shape::Class => {
                let class = self.types.all[of as usize].key;
                let kind = self.declarations.classes[class as usize].kind;
                let hash = self.tables.names.intern(b"hash");

                kind != NodeKind::Class || !self.sharp(class) || self.find(of, hash).is_some()
            }
            _ => true,
        }
    }

    /// Refuses a test of `value`, of `of`, for `null`, which it never is.
    fn never_null(&mut self, at: At, of: TypeId, code: &'static str) {
        if self.condition_at == Some(at) || matches!(of, NEVER | VOID) || self.types.is_any(of) || self.untyped(of) {
            return;
        }
        if self.types.holds(of, NULL) {
            return;
        }
        self.found_once("redundant-comparison", at);
        self.found(code, at);
    }

    /// Whether the pattern at `pattern` is `null` alone.
    fn null_pattern(&self, pattern: At) -> bool {
        let mut inner = pattern;
        while let &[one] = self.parts(inner).as_slice() {
            if self.kind(inner) == NodeKind::NotPattern {
                return false;
            }
            inner = one;
        }

        self.text(self.name(inner)) == b"null"
    }

    fn throwable(&mut self, of: TypeId) -> bool {
        match self.types.shape(of) {
            Shape::Any | Shape::Never | Shape::Parameter => true,
            Shape::Union => self.types.all[of as usize].arguments.clone().into_iter().all(|one| self.throwable(one)),
            Shape::Class => {
                let class = self.types.all[of as usize].key;

                self.outside_throws(class) || self.ancestors(class).into_iter().any(|above| self.outside_throws(above))
            }
            _ => false,
        }
    }

    /// Whether every value of `of`, which holds no null, is a `wanted`, where a running program can tell: a type
    /// parameter or a collection's element type is not one.
    fn always_is(&mut self, of: TypeId, wanted: TypeId) -> bool {
        self.told(wanted) && of != NEVER && !self.types.is_any(of) && self.fits(of, wanted)
    }

    /// Whether no value of `of` is a `wanted` scalar: each value of `of` is another scalar or a collection.
    fn never_both(&self, of: TypeId, wanted: TypeId) -> bool {
        // No scalar and no collection is an object of a PHP# class, except those two the engine makes of a string.
        let object = self.types.shape(wanted) == Shape::Class && {
            let class = self.types.all[wanted as usize].key;

            matches!(self.declarations.classes[class as usize].kind, NodeKind::Class | NodeKind::Enum)
                && self.sharp(class)
                && !self.is_named(wanted, &[b"Sharp\\Bytes", b"Sharp\\Class"])
        };
        if !object && !matches!(wanted, BOOL | INT | FLOAT | TEXT) {
            return false;
        }
        let never = |one: TypeId| match self.types.shape(one) {
            Shape::List | Shape::Map | Shape::Set | Shape::Tuple => true,
            Shape::Literal => wanted != BOOL,
            _ => matches!(one, BOOL | INT | FLOAT | TEXT) && one != wanted,
        };
        match self.types.shape(of) {
            Shape::Union => self.types.all[of as usize].arguments.iter().all(|&one| never(one)),
            _ => never(of),
        }
    }

    /// Whether the `is` at `at` tests a list no element of which the list pattern's types match, and whether it asks
    /// for the opposite.
    fn never_listed(&mut self, at: At) -> Option<bool> {
        let parts = self.parts(at);
        if self.kind(at) != NodeKind::Is || parts.len() != 2 {
            return None;
        }
        let mut pattern = parts[1];
        let mut negated = false;
        while matches!(self.kind(pattern), NodeKind::Pattern | NodeKind::NotPattern) {
            negated ^= self.kind(pattern) == NodeKind::NotPattern;
            pattern = *self.parts(pattern).first()?;
        }
        if self.kind(pattern) != NodeKind::ListPattern {
            return None;
        }
        let mut wanted = Vec::new();
        for mut element in self.parts(pattern) {
            while matches!(self.kind(element), NodeKind::ListPatternElement | NodeKind::Pattern) {
                element = *self.parts(element).first()?;
            }
            if self.kind(element) == NodeKind::TypePattern
                && let Some(hint) = self.child(element, NodeKind::Hint)
                && self.case(hint).is_none()
            {
                wanted.push(self.hint(hint, self.class, self.member));
            }
        }
        let of = self.type_at(parts[0]);
        let lists = match self.types.shape(of) {
            Shape::Union => self.types.all[of as usize].arguments.to_vec(),
            _ => vec![of],
        };
        let never = !wanted.is_empty()
            && lists.into_iter().all(|list| match self.types.shape(list) {
                Shape::List => {
                    let element = self.types.argument(list, 0);

                    element == NEVER || wanted.iter().any(|&wanted| self.never_both(element, wanted))
                }
                _ => false,
            });

        never.then_some(negated)
    }

    fn told(&mut self, wanted: TypeId) -> bool {
        match self.types.shape(wanted) {
            Shape::Union => self.types.all[wanted as usize].arguments.clone().iter().all(|&one| self.told(one)),
            Shape::Class => self.types.all[wanted as usize].arguments.is_empty(),
            // A collection's element types are told where they are ones that are.
            Shape::List | Shape::Set | Shape::Map => {
                self.types.all[wanted as usize].arguments.clone().iter().all(|&one| self.told(one))
            }
            _ => matches!(wanted, BOOL | INT | FLOAT | TEXT),
        }
    }

    /// Refuses a `??` or `??=` at `at` whose left side `left` is never null. A `Map` key may be missing, and a `List`
    /// index throws instead.
    fn coalesced(&mut self, at: At, left: At, held: TypeId) {
        if self.kind(left) == NodeKind::ArrayAccess {
            let Some(&collection) = self.parts(left).first() else {
                return;
            };
            let of = self.type_at(collection);
            let of = self.types.without(of, NULL);
            if matches!(self.types.shape(of), Shape::List | Shape::Tuple) {
                self.found("invalid-array-access", left);
            }

            return;
        }
        let open = held != MIXED && matches!(self.types.shape(held), Shape::Any | Shape::Parameter | Shape::Variable);
        if !open && !self.types.holds(held, NULL) {
            self.found("redundant-null-coalesce", at);
        }
    }

    /// What stands before a member's name: its type, whether a class was named, and whether `?.` guards it.
    fn receiver(&mut self, at: At, before: At, guarded: bool) -> (TypeId, bool, bool) {
        if let Some(named) = self.static_target(before) {
            return (named, true, false);
        }
        if self.kind(before) == NodeKind::TypeOf {
            return (self.type_of(before), true, false);
        }
        let held = self.value(before, ANY);
        let mut of = self.needed(held, before);
        let nullable = self.types.holds(of, NULL);
        // Inside a chain that a `?.` already leaves, only a member that may itself be null needs another.
        let skipped = self.shortened == Some(before);
        if guarded && (!nullable || skipped) && !self.types.is_any(of) {
            self.found("redundant-nullsafe-operator", at);
        }
        let guarded = guarded || self.skips(before);
        if nullable {
            if !guarded {
                if matches!(self.kind(at), NodeKind::MethodCall | NodeKind::NullSafeMethodCall) {
                    self.nullable(of, at, "possible-method-access-on-null", "method-access-on-null");
                } else {
                    self.nullable(of, at, "possibly-null-property-access", "null-property-access");
                }
            }
            of = self.types.without(of, NULL);
        }

        (of, false, nullable && guarded)
    }

    /// Whether the body being checked reads the private members of `class`. The measured project holds several copies
    /// of one library, so a class is known by its name.
    fn shares(&self, class: u32) -> bool {
        let outer = |one: u32| &self.declarations.classes[self.declarations.classes[one as usize].outer as usize];

        outer(class).name == outer(self.class).name
    }

    /// The property `called` of a value of any of the classes of the union `of`, when each has it.
    fn shared_property(&mut self, of: TypeId, called: Name, at: At) -> Option<TypeId> {
        if self.types.shape(of) != Shape::Union {
            return None;
        }
        let classes = self.types.all[of as usize].arguments.clone();

        classes.into_iter().try_fold(NEVER, |all, one| {
            let (member, given) = self.find(one, called)?;
            self.reach(member, false, at, "invalid-property-read");
            let value = self.value_of(member);
            let value = self.apply(value, &given);

            Some(self.types.unite(all, value))
        })
    }

    /// The element the named tuple `of` calls `called`.
    fn element_named(&self, of: TypeId, called: Name) -> Option<TypeId> {
        let key = self.types.all[of as usize].key;
        if self.types.shape(of) != Shape::Tuple || key == 0 {
            return None;
        }
        let number = self.tuples[key as usize - 1].iter().position(|&one| one == called)?;

        Some(self.types.argument(of, number))
    }

    /// Refuses the type argument written at `at` when it isn't of the bound of the parameter it is given to.
    fn bounded(&mut self, parameter: TypeId, argument: TypeId, given: &Given, at: At) {
        let Some(bound) = self.bound_of(parameter) else {
            return;
        };
        let bound = self.apply(bound, given);
        // What holds no object compares by value, so it is `Equatable` already.
        let equatable = self.is_named(bound, &[b"Sharp\\Equatable"]) && self.scalar(argument);
        if !equatable && !self.fits(argument, bound) {
            self.found_once("template-constraint-violation", at);
        }
    }

    /// Refuses the call at `at` when an argument fixes a type parameter of `member` outside its bound, and forgets
    /// the call's written type arguments.
    fn inferred_bounds(&mut self, member: u32, given: &Given, at: At) {
        let count = self.declarations.members[member as usize].type_parameters().len();
        for number in 0..count {
            let parameter = self.types.make(Shape::Parameter, (member << 8) | number as u32, &[]);
            if self.written_arguments.contains(&parameter) {
                self.written_arguments.retain(|&one| one != parameter);
            } else if let Some(&(_, argument)) = given.iter().find(|one| one.0 == parameter) {
                self.bounded(parameter, argument, given, at);
            }
        }
        if count > 0 && !self.handed.contains(&at.file) {
            let taken = (0..count)
                .map(|number| {
                    let parameter = self.types.make(Shape::Parameter, (member << 8) | number as u32, &[]);
                    given.iter().find(|one| one.0 == parameter).map_or(parameter, |one| one.1)
                })
                .collect();
            self.answers.entry(at.file).or_default().type_arguments.push((at.row, taken));
        }
    }

    /// Refuses a type argument of `class` written in a type that isn't of its parameter's bound.
    fn hinted_bounds(&mut self, class: u32, arguments: &[TypeId], at: At) {
        let project = (at.file as usize) < self.tables.files.len() && !self.library(at.file);
        // A bound may name the type it bounds, which is read once.
        if !project || self.bounding {
            return;
        }
        self.bounding = true;
        let mut given = Given::new();
        for (number, &argument) in arguments.iter().enumerate() {
            let parameter = self.types.make(Shape::Parameter, 0x8000_0000 | (class << 8) | number as u32, &[]);
            given.push((parameter, argument));
            self.bounded(parameter, argument, &given, at);
        }
        self.bounding = false;
    }

    /// The hint a type parameter is bound by.
    fn bound_of(&mut self, of: TypeId) -> Option<TypeId> {
        let key = self.types.all[of as usize].key;
        let at = (key & 0xff) as usize;
        if key & 0x8000_0000 != 0 {
            let class = (key & 0x7fff_ffff) >> 8;
            let hint = self.declarations.classes[class as usize].parameters.get(at)?.1?;

            return Some(self.hint(hint, class, u32::MAX));
        }
        let member = key >> 8;
        let owner = &self.declarations.members[member as usize];
        let (hint, class) = (owner.type_parameters().get(at)?.1?, owner.class);

        Some(self.hint(hint, class, member))
    }

    fn property(&mut self, at: At, parts: &[At], wanted: TypeId) -> TypeId {
        let &[before, after] = parts else {
            return ANY;
        };
        if self.global(before) {
            // `global` is the standard library's alone: elsewhere it is a name that names no class.
            if !self.library(before.file) {
                self.found("non-existent-class-like", before);

                return ANY;
            }
            let called = self.name(after);

            return self.outside_constant(called).unwrap_or_else(|| self.unknown("a constant nothing declares"));
        }
        self.bare_new(before);
        let guarded = self.kind(at) == NodeKind::NullSafePropertyAccess;
        let (of, named, optional) = self.receiver(at, before, guarded);
        // What a missing name gives has no member either, which only the name is refused for.
        if self.types.is_lost(of) {
            self.missed = Some(at);

            return of;
        }
        let called = self.name(after);
        if !named && self.lacks_case(of, called, false) {
            self.found("invalid-machine", after);

            return ANY;
        }
        // A class value reflects, and reads no static.
        if !named
            && self.types.shape(of) == Shape::Class
            && Some(self.types.all[of as usize].key) == self.prelude(b"Sharp\\Class")
            && let Some(&held) = self.types.all[of as usize].arguments.first()
            && let Some((member, _)) = self.find(held, called)
            && (self.declarations.members[member as usize].is_static
                || self.declarations.members[member as usize].sort == Sort::Constant)
        {
            self.found("invalid-class-string-expression", at);

            return ANY;
        }
        // A named tuple's element comes before a collection's member of the same name.
        if let Some(value) = self.element_named(of, called) {
            return if optional { self.types.unite(value, NULL) } else { value };
        }
        let Some((member, given)) = self.find(of, called).or_else(|| self.extension(of, called)) else {
            let of = self.as_bound(of);
            if !named && (of == OBJECT || of == MIXED) {
                let code = if of == OBJECT { "ambiguous-object-property-access" } else { "mixed-property-access" };
                self.found(code, at);

                return ANY;
            }
            if self.types.shape(of) == Shape::Class && !self.open(self.types.all[of as usize].key) {
                self.found("non-existent-property", at);
                self.missed = Some(at);

                return self.types.lost();
            }
            if let Some(value) = self.shared_property(of, called, at) {
                return if optional { self.types.unite(value, NULL) } else { value };
            }

            let shape = self.types.shape(of);
            if !named && (self.scalar(of) || matches!(shape, Shape::List | Shape::Map | Shape::Set)) {
                self.found("invalid-property-access", at);

                return ANY;
            }
            if !named && shape == Shape::Function {
                self.found("non-existent-property", at);

                return ANY;
            }

            if self.arms_lack(of, called, at, "non-existent-property", "invalid-property-access") {
                return ANY;
            }

            return self.unknown("a property of another type");
        };
        self.runs(at, member, of);
        self.conditioned_value(member, at);
        if named {
            self.constructor_value(member, at);
        }
        let sort = self.declarations.members[member as usize].sort;
        // A class value reflects, and reads no static.
        if self.kind(before) == NodeKind::TypeOf && sort == Sort::Constant {
            self.found("invalid-class-string-expression", at);
        }
        if !named && sort == Sort::Constant {
            self.found("non-existent-property", at);
        } else if named && sort == Sort::Property && !self.declarations.members[member as usize].is_static {
            self.found("invalid-static-property-access", at);
        } else {
            let writes = self.writing == Some(at) && !self.compound;
            let code = if writes { "invalid-property-write" } else { "invalid-property-read" };
            self.reach(member, writes, at, code);
            if writes {
                self.wrote(member);
            }
        }
        self.needs_line(member, at);
        let mut value = self.value_of(member);
        if let Some(class) = self.bare_generic(before).filter(|_| named) {
            match sort {
                // A constant holds no type argument.
                Sort::Method | Sort::Constant => {}
                Sort::Case if self.testing => {}
                Sort::Case => self.unfixed_of_class(class, &given, wanted, at),
                _ => self.found_once("missing-template-parameter", at),
            }
        }
        if self.declarations.members[member as usize].sort == Sort::Method {
            let count = self.declarations.members[member as usize].parameters.len();
            let mut all = vec![value];
            for number in 0..count {
                all.push(self.parameter_of(member, number));
            }
            let source = self.method_source(member);
            value = self.types.make(Shape::Function, source, &all);
            self.unfixed_of_member(member, &given, value, wanted, at);
            // A method taken as a value may run wherever it goes, so its effects count here.
            self.effects.made.push(member | effects::TAKES_OTHER);
        }
        let mut value = self.apply(value, &given);
        if self.readonly_object(of) {
            if self.writing == Some(at) {
                self.found("invalid-property-write", at);
            } else if sort == Sort::Method && !self.readonly_method(member) {
                self.found("missing-readonly-marker", at);
            }
            value = self.freeze(value);
        }
        if !named && sort == Sort::Property && self.kind(before) == NodeKind::ConstantAccess {
            let root = self.read(before);
            if root.is_none() {
                self.parallel_read(None, value);
            }
        }

        self.left_by_chain(at, value, optional)
    }

    /// The arguments of a call of `member`, checked against its parameters.
    /// Whether `member`, a method that isn't `async`, calls the parameter in `slot` inside a `try` that has a
    /// `finally`, and `got`, the function passed to it, gives an `Async`: the `finally` runs before anything awaits it,
    /// spec section 34.
    fn escapes_finally(&mut self, member: u32, slot: usize, got: TypeId) -> bool {
        let declared = &self.declarations.members[member as usize];
        let (at, asynchronous, name) = (declared.at, declared.is_async, declared.parameters[slot].name);
        if asynchronous || at.file as usize >= self.tables.files.len() || self.types.shape(got) != Shape::Function {
            return false;
        }
        let result = self.types.argument(got, 0);
        if self.run(result) == result {
            return false;
        }
        let of = |row: u32| At { file: at.file, row };
        let end = |checker: &Self, row: u32| checker.tables.files[at.file as usize][row as usize].end;
        (at.row + 1..end(self, at.row))
            .filter(|&row| {
                self.kind(of(row)) == NodeKind::Try && self.child(of(row), NodeKind::TryFinallyClause).is_some()
            })
            .filter_map(|row| self.child(of(row), NodeKind::Block))
            .flat_map(|block| block.row + 1..end(self, block.row))
            .filter(|&row| self.kind(of(row)) == NodeKind::FunctionCall)
            .filter_map(|row| self.parts(of(row)).first().map(|&called| self.name(called)))
            .any(|full| self.text(full).rsplit(|&byte| byte == b'\\').next() == Some(self.text(name)))
    }

    /// Refuses a lambda that only awaits one call, where the call it awaits is what is wanted.
    fn only_awaits(&mut self, value: At, wanted: TypeId) {
        if !matches!(self.kind(value), NodeKind::ArrowFunction | NodeKind::Closure)
            || self.text(self.name(value)) != b"async"
        {
            return;
        }
        if self.types.shape(wanted) != Shape::Function {
            return;
        }
        let result = self.types.argument(wanted, 0);
        if self.run(result) == result {
            return;
        }
        let Some(&body) = self.parts(value).last() else {
            return;
        };
        let parts = self.parts(body);
        if self.kind(body) == NodeKind::UnaryPrefix
            && parts.len() == 2
            && self.text(self.name(parts[0])) == b"await"
            && self.kind(parts[1]) == NodeKind::MethodCall
        {
            self.found("await-of-value", value);
        }
    }

    fn given(&mut self, member: u32, arguments: Option<At>, given: &mut Given, at: At) {
        let fixed = std::mem::take(&mut self.fixed_arguments);
        // A plain function's `array` takes a list as readily as a map, so only PHP# code asks a Map for its keys.
        let outer = self.plain_arguments;
        self.plain_arguments = self.declarations.members[member as usize].at.file as usize >= self.tables.files.len();
        self.given_each(member, arguments, given, at);
        self.plain_arguments = outer;
        self.fixed_arguments = fixed;
    }

    fn given_each(&mut self, member: u32, arguments: Option<At>, given: &mut Given, at: At) {
        let written = arguments.map(|list| self.parts(list)).unwrap_or_default();
        let count = self.declarations.members[member as usize].parameters.len();
        let mut had = vec![false; count];
        let mut named_before = vec![false; count];
        let mut position = 0;
        let mut unknown = false;
        // An argument named twice is refused, and what it leaves out goes with it.
        let mut twice = false;
        let variadic = self.declarations.members[member as usize].parameters.last().is_some_and(|one| one.variadic);
        if written.len() > count && !variadic {
            self.found("too-many-arguments", written[count]);
        }
        for argument in written {
            let inner = self.parts(argument);
            let (slot, value) = match (self.kind(argument), inner.as_slice()) {
                (NodeKind::NamedArgument, &[named, value]) => {
                    let called = self.name(named);
                    let slot =
                        self.declarations.members[member as usize].parameters.iter().position(|one| one.name == called);
                    match slot {
                        None => {
                            self.found("invalid-named-argument", argument);
                            unknown = true;
                        }
                        Some(slot)
                            if had[slot] && !self.declarations.members[member as usize].parameters[slot].variadic =>
                        {
                            let code = if named_before[slot] {
                                "duplicate-named-argument"
                            } else {
                                "named-argument-overrides-positional"
                            };
                            self.found(code, argument);
                            twice = true;
                        }
                        Some(slot) => named_before[slot] = true,
                    }
                    (slot, value)
                }
                (_, &[value]) => {
                    let slot = if position < count { Some(position) } else { variadic.then(|| count - 1) };
                    position += 1;
                    (slot, value)
                }
                _ => continue,
            };
            let Some(slot) = slot else {
                self.value(value, ANY);
                continue;
            };
            had[slot] = true;
            let mut parameter = self.parameter_of(member, slot);
            let placed =
                matches!(self.kind(value), NodeKind::ConstantAccess | NodeKind::PropertyAccess | NodeKind::ArrayAccess);
            if self.declarations.members[member as usize].parameters[slot].by_reference && !placed {
                self.found("invalid-pass-by-reference", value);
            }
            // A variadic parameter takes one element at a time, or a whole list that is spread.
            let spread = self.name(argument) != 0 && self.kind(argument) == NodeKind::PositionalArgument;
            if self.declarations.members[member as usize].parameters[slot].variadic && !spread {
                parameter = self.types.argument(parameter, 0);
            }
            let mut wanted = self.apply(parameter, given);
            // The database reads an `Expression<F>` argument, so it is the lambda itself, one expression.
            let held = self.types.without(wanted, NULL);
            if self.types.shape(held) == Shape::Class && self.expression(held) {
                let blocked = self.parts(value).iter().any(|&part| self.kind(part) == NodeKind::Block);
                if !matches!(self.kind(value), NodeKind::ArrowFunction | NodeKind::Closure) || blocked {
                    self.found("invalid-argument", value);
                    self.value(value, ANY);
                    continue;
                }
                wanted = self.types.argument(held, 0);
                parameter = wanted;
                self.query_lambda(member, value, wanted);
            }
            let reached = !self.now.dead;
            let mut got = self.value(value, wanted);
            // What throws gives the argument nothing, and neither does a call of a method that returns nothing.
            if reached && got == NEVER || got == VOID {
                self.found("no-value", value);
            }
            if spread && self.types.is_lost(got) {
                self.found("invalid-argument", value);
            }
            // A class value never changes, so `Class.of` reads a readonly object and gives a writable class.
            let owner = self.declarations.members[member as usize].class;
            if self.text(self.declarations.classes[owner as usize].name) == b"Sharp\\Class" {
                got = self.thaw(got);
                // `Class.of` takes an object, and a collection or a scalar is none.
                if matches!(self.types.shape(got), Shape::List | Shape::Map | Shape::Set | Shape::Int | Shape::Float) {
                    self.found("template-constraint-violation", value);
                    continue;
                }
            }
            let written = match self.text(self.name(value)) {
                b"true" if self.kind(value) == NodeKind::Literal => TRUE,
                b"false" if self.kind(value) == NodeKind::Literal => FALSE,
                _ => got,
            };
            let variable = self.types.make(Shape::Variable, (member << 8) | slot as u32, &[]);
            given.push((variable, written));
            self.exact = true;
            self.learn(parameter, got, given);
            self.exact = false;
            // A method's own type parameter is writable unless `readonly` is written before it.
            let declared = &self.types.all[parameter as usize];
            let ours = (self.declarations.members[member as usize].at.file as usize) < self.tables.files.len();
            if ours
                && declared.shape == Shape::Parameter
                && declared.key < 0x8000_0000
                && !declared.readonly
                && self.types.all[got as usize].readonly
            {
                self.found("invalid-argument", value);
                continue;
            }
            let wanted = self.apply(parameter, given);
            self.take(got, wanted, value, "invalid-argument", "possibly-null-argument");
            self.only_awaits(value, wanted);
            if self.escapes_finally(member, slot, got) {
                self.found("async-escapes-finally", value);
            }
            // Today's check encodes a local as it is declared, whatever narrower value it was given.
            let encoded = self.read(value).map_or(got, |local| self.locals[local].declared);
            if self.encodes(member, slot) && self.unwritable_key(encoded, &mut Vec::new()) {
                self.found("invalid-json-key", argument);
            }
        }
        let missing = self.declarations.members[member as usize]
            .parameters
            .iter()
            .zip(&had)
            .any(|(parameter, &had)| !had && !parameter.default && !parameter.variadic);
        // A name no parameter has may be the missing one, misspelled.
        if missing && !unknown && !twice {
            self.found("too-few-arguments", at);
        }
        self.defaults(member, &had, given);
    }

    /// Whether the class type `of` is the standard library's `Expression`.
    fn expression(&self, of: TypeId) -> bool {
        let class = self.types.all[of as usize].key;

        self.text(self.declarations.classes[class as usize].name) == b"Sharp\\Data\\Expression"
    }

    /// The arguments of a call of the function value `value`, checked against the parameters its type lists, and
    /// what it returns.
    fn applied(&mut self, mut value: TypeId, arguments: Option<At>, at: At) -> TypeId {
        let nullable = value != NULL && self.types.holds(value, NULL);
        let guarded = self.kind(at) == NodeKind::NullSafeFunctionCall;
        if nullable {
            if !guarded {
                self.found("invalid-callable", at);
            }
            value = self.types.without(value, NULL);
        }
        if self.types.shape(value) != Shape::Function {
            if self.scalar(value) || value == MIXED && !nullable {
                self.found("invalid-callable", at);
            }
            self.loose(arguments);

            return ANY;
        }
        let taken = self.types.all[value as usize].arguments.clone();
        let written = arguments.map(|list| self.parts(list)).unwrap_or_default();
        // A spread gives as many as its list holds, and a name is no part of a function type.
        let counted = written.iter().all(|&one| self.kind(one) == NodeKind::PositionalArgument && self.name(one) == 0);
        if counted && written.len() + 1 > taken.len() {
            self.found("too-many-arguments", at);
        } else if counted && written.len() + 1 < taken.len() {
            self.found("too-few-arguments", at);
        }
        for (number, argument) in written.into_iter().enumerate() {
            let Some(&given) = self.parts(argument).last() else {
                continue;
            };
            let wanted = taken.get(number + 1).copied().filter(|_| counted);
            let got = self.value(given, wanted.unwrap_or(ANY));
            if let Some(wanted) = wanted {
                self.take(got, wanted, given, "invalid-argument", "possibly-null-argument");
            }
        }

        let returned = taken.first().copied().unwrap_or(ANY);

        if nullable && guarded { self.types.unite(returned, NULL) } else { returned }
    }

    /// Whether a value of `of` is a number, a text or a `bool`, which has no property and takes no call.
    fn scalar(&self, of: TypeId) -> bool {
        matches!(self.types.shape(of), Shape::Bool | Shape::Int | Shape::Float | Shape::Text | Shape::Literal)
    }

    /// Types the arguments of a call whose parameters nothing names.
    fn loose(&mut self, arguments: Option<At>) {
        for argument in arguments.map(|list| self.parts(list)).unwrap_or_default() {
            if let Some(&value) = self.parts(argument).last() {
                self.value(value, ANY);
            }
        }
    }

    /// Reports `code` for a method or function nothing declares. Nothing types a parameter of a lambda it is given,
    /// which today's check reports too.
    fn report_missing(&mut self, code: &'static str, arguments: Option<At>, at: At) {
        self.untyped_lambdas(arguments);
        self.missed = Some(at);
        self.found(code, at);
    }

    /// Walks the arguments of a call of what nothing declares.
    fn untyped_lambdas(&mut self, arguments: Option<At>) {
        for argument in arguments.map(|list| self.parts(list)).unwrap_or_default() {
            if let Some(&value) = self.parts(argument).last() {
                let lambda = matches!(self.kind(value), NodeKind::ArrowFunction | NodeKind::Closure);
                self.value(value, if lambda { MIXED } else { ANY });
            }
        }
    }

    fn call(&mut self, at: At, parts: &[At], wanted: TypeId) -> TypeId {
        let &[before, after, ..] = parts else {
            return ANY;
        };
        if self.global(before) {
            let arguments = self.child(at, NodeKind::ArgumentList);
            if !self.library(before.file) {
                self.loose(arguments);
                self.found("non-existent-class-like", before);

                return ANY;
            }
            let called = self.name(after);

            return self.native_call(called, b"", arguments, at);
        }
        if let Some(called) = self.engine_function(before, after) {
            let value = self.native_call(called, ENGINE, self.child(at, NodeKind::ArgumentList), at);
            // A set is the engine's list of its values, so what the engine gives as a list is the set asked for.
            let asked = self.types.without(wanted, NULL);
            let set = self.types.shape(value) == Shape::List && self.types.shape(asked) == Shape::Set;

            return if set { asked } else { value };
        }
        if let Some((called, namespace)) = self.namespace_function(before, after) {
            let value = self.native_call(called, &namespace, self.child(at, NodeKind::ArgumentList), at);
            self.plain_call(at, value);

            return value;
        }
        if self.in_law
            && self.alone == Some(at)
            && let Some(class) = self.called_law(at)
        {
            let member = self.declarations.laws[&(class, self.name(after))];
            let mut given = Given::new();
            self.given(member, self.child(at, NodeKind::ArgumentList), &mut given, at);

            return VOID;
        }
        self.bare_new(before);
        let start = self.effects.made.len();
        let guarded = self.kind(at) == NodeKind::NullSafeMethodCall;
        let alone = self.alone == Some(at);
        let receiver = self.index_root(before).or_else(|| self.read(before)).map(|local| (local, self.was_read(local)));
        let (of, named, optional) = self.receiver(at, before, guarded);
        let called = self.name(after);
        let arguments = self.child(at, NodeKind::ArgumentList);
        if self.types.is_lost(of) {
            self.untyped_lambdas(arguments);
            self.missed = Some(at);

            return of;
        }
        self.search_selects(at, before, of, called, arguments);
        if named {
            self.case_built(of, called, at);
        } else if self.lacks_case(of, called, true) {
            self.loose(arguments);
            self.found("invalid-machine", after);

            return ANY;
        }
        let found = self.find(of, called).or_else(|| self.extension(of, called));
        let Some((member, mut given)) = found.or_else(|| self.class_value(before, of, called)) else {
            let of = self.as_bound(of);
            if self.types.shape(of) == Shape::Class {
                let class = self.types.all[of as usize].key;
                if self.declarations.classes[class as usize].kind == NodeKind::Enum {
                    match self.text(called) {
                        b"cases" => {
                            self.loose(arguments);

                            return self.types.make(Shape::List, 0, &[of]);
                        }
                        b"from" => {
                            self.loose(arguments);

                            return of;
                        }
                        b"tryFrom" => {
                            self.loose(arguments);

                            return self.types.unite(of, NULL);
                        }
                        _ => {}
                    }
                }
                if self.open(class) {
                    self.loose(arguments);

                    return self.unknown("a member of a class above");
                }
                // A class value reflects, and calls no static.
                if Some(class) == self.prelude(b"Sharp\\Class")
                    && let Some(&of) = self.types.all[of as usize].arguments.first()
                    && let Some((member, _)) = self.find(of, called)
                    && self.declarations.members[member as usize].is_static
                {
                    self.loose(arguments);
                    self.found("invalid-class-string-expression", at);

                    return ANY;
                }
                let renamed = self.renamed_member(of, called);
                let code = if renamed { "renamed-sdk-name" } else { "non-existent-method" };

                self.report_missing(code, arguments, at);

                return self.types.uncalled();
            }

            if matches!(self.types.shape(of), Shape::List | Shape::Map | Shape::Set) {
                self.report_missing("non-existent-method", arguments, at);

                return self.types.uncalled();
            }

            if !named && (of == OBJECT || of == MIXED) {
                let code = if of == OBJECT { "ambiguous-object-method-access" } else { "mixed-method-access" };
                self.report_missing(code, arguments, at);

                return self.types.uncalled();
            }

            if !named && (self.scalar(of) || self.types.shape(of) == Shape::Function) {
                self.report_missing("non-existent-method", arguments, at);

                return self.types.uncalled();
            }

            // A call on what a missing name gives is missing too.
            if self.missed == Some(before) {
                self.untyped_lambdas(arguments);
                self.missed = Some(at);

                return self.types.lost();
            }
            self.loose(arguments);
            if self.arms_lack(of, called, at, "non-existent-method", "non-existent-method") {
                return ANY;
            }

            return self.unknown("a method of another type");
        };
        self.runs(at, member, of);
        if alone && self.must_use(member) {
            self.found("unused-method-call", at);
        }
        if alone && self.declarations.members[member as usize].mutates {
            self.frozen_write(before);
            self.change(before);
            let class = self.declarations.members[member as usize].class;
            let owner = self.declarations.classes[self.declarations.classes[class as usize].outer as usize].name;
            // Each of these makes the list it leaves from the list it found.
            if self.text(owner) == b"Sharp\\ListMembers"
                && matches!(
                    self.text(called),
                    b"add" | b"insert" | b"remove" | b"removeAt" | b"removeFirst" | b"removeLast"
                )
            {
                self.counted(before);
            }
            self.parallel_mutate(before);
            if let Some((local, _)) = receiver {
                self.changes_collection(local, before);
            }
        }
        if let Some((local, read)) = receiver
            && alone
            && self.declarations.members[member as usize].mutates
        {
            self.set_read(local, read);
            self.changed(local, before);
        }
        self.query_call(of, before, called, arguments);
        self.route_call(of, called, arguments);
        if !named && self.readonly_object(of) && self.frozen_refuses(member) {
            self.found("missing-readonly-marker", at);
        }
        if named {
            self.constructor_value(member, at);
        }
        let owner = &self.declarations.members[member as usize];
        let sort = owner.sort;
        let through_class = named && matches!(self.kind(before), NodeKind::ConstantAccess | NodeKind::GenericClass);
        let (written, is_static) = (owner.at, owner.is_static);
        let interface = through_class
            && self.types.shape(of) == Shape::Class
            && self.declarations.classes[self.types.all[of as usize].key as usize].kind == NodeKind::Interface;
        if self.is_super(before)
            && (written.file as usize) < self.tables.files.len()
            && self.modified(written, b"abstract")
        {
            self.found("abstract-super-call", at);
        }
        if interface && sort == Sort::Method {
            self.found("static-access-on-interface", at);
        } else if through_class && sort == Sort::Method && !is_static && self.find(of, called).is_some() {
            self.found("invalid-static-method-access", at);
        }
        self.reach(member, false, at, "invalid-method-access");
        if sort != Sort::Method && sort != Sort::Case {
            let value = self.value_of(member);
            let value = self.apply(value, &given);

            return self.applied(value, arguments, at);
        }
        // What the receiver's type gives is fixed, so no argument of the call widens it.
        let open = self.written_arguments.len();
        for &(parameter, to) in &given {
            // A receiver that names no argument, or names another parameter, leaves this one to the call.
            if to != NEVER && !self.types.is_any(to) && self.types.shape(to) != Shape::Parameter {
                self.written_arguments.push(parameter);
            }
        }
        if let Some(list) = self.child(at, NodeKind::TypeArgumentList) {
            for (number, hint) in self.parts(list).into_iter().enumerate() {
                let argument = self.hint(hint, self.class, self.member);
                let parameter = self.types.make(Shape::Parameter, (member << 8) | number as u32, &[]);
                given.push((parameter, argument));
                self.written_arguments.push(parameter);
                self.bounded(parameter, argument, &given, hint);
            }
        }
        let returned = self.value_of(member);
        if !self.types.is_any(wanted) && named {
            self.learn(returned, wanted, &mut given);
        }
        let receiver_kind = self.receiver_kind((!named).then_some(before));
        self.parallel_call((!named).then_some(before), member);
        let site = self.parallel_start(member, of, arguments);
        let held = self.values_held();
        let rigid = match self.types.shape(of) {
            Shape::Class if !named => self.types.all[of as usize].arguments.to_vec(),
            _ => Vec::new(),
        };
        let rigid = rigid.into_iter().filter(|&one| self.types.shape(one) == Shape::Parameter).collect();
        let outer = std::mem::replace(&mut self.rigid, rigid);
        let before_lost = std::mem::replace(&mut self.learned_lost, false);
        self.given(member, arguments, &mut given, at);
        let learned_lost = std::mem::replace(&mut self.learned_lost, before_lost);
        self.rigid = outer;
        self.inferred_bounds(member, &given, at);
        self.written_arguments.truncate(open);
        if site == Some(true) {
            self.parallel_end(None);
        } else if site == Some(false) {
            // `parallel()` refuses its function's effects itself, with what to write instead.
            self.drop_values(held);
            let mapped = self.text(called) == b"map";
            let result = self.apply(returned, &given);
            let item = (mapped && self.types.shape(result) == Shape::List).then(|| self.types.argument(result, 0));
            self.parallel_end(item);
        }
        self.data_call(member, &given, at);
        let declared = self.value_of(member);
        self.unfixed_of_member(member, &given, declared, wanted, at);
        // What is built on a type argument nothing fixes is `Any?`, as today's check takes it.
        if self
            .report
            .found
            .last()
            .is_some_and(|found| found.code == "missing-template-parameter" && found.row == at.row)
        {
            let count = self.declarations.members[member as usize].type_parameters().len();
            for number in 0..count {
                let parameter = self.types.make(Shape::Parameter, (member << 8) | number as u32, &[]);
                if !given.iter().any(|one| one.0 == parameter) {
                    given.push((parameter, MIXED));
                }
            }
        }
        if let Some(class) = self.bare_generic(before).filter(|_| named) {
            self.unfixed_of_class(class, &given, ANY, at);
        }
        let written = self.declarations.members[member as usize].type_parameters().len();
        if let Some(list) = self.child(at, NodeKind::TypeArgumentList)
            && self.parts(list).len() > written
        {
            self.found("excess-template-parameter", at);
        }
        let owner = self.declarations.classes[self.declarations.members[member as usize].class as usize].name;
        let method = self.text(called).to_vec();
        if method == b"run" && self.text(owner) == b"Sharp\\Net\\Tenants" {
            let taken = self.parameter_of(member, 0);
            let tenant = self.apply(taken, &given);
            self.tenant_run(at, tenant);
        }
        self.needs_line(member, at);
        let externed = self.externed(owner, &method);
        let reached = externed.unwrap_or(member);
        let returned = self.apply(returned, &given);
        let maps = self.is_routes(of) || self.is_routes(returned) || self.takes_routes(arguments);
        if self.reads_attributes(member, &given) {
            self.effects.made.truncate(start);
        } else {
            let takes = self.takes(arguments);
            let entry = externed.unwrap_or(reached | receiver_kind | takes);
            self.ran(at, maps, entry, start);
        }
        let mut value = self.apply(returned, &given);
        // A type argument a missing name leaves unfixed makes what the call gives of it unknown.
        if learned_lost && self.types.shape(declared) == Shape::Parameter {
            self.missed = Some(at);
            value = MIXED;
        }
        if value == NEVER {
            self.now.dead = true;
        }
        if self.declarations.members[member as usize].at.file as usize >= self.tables.files.len() {
            self.plain_call(at, value);
        }
        if self.declarations.members[member as usize].is_async {
            if let Some(promise) = self.prelude(b"Sharp\\Async") {
                value = self.types.make(Shape::Class, promise, &[value]);
            }
        }

        if value == VOID { value } else { self.left_by_chain(at, value, optional) }
    }

    fn function(&mut self, at: At, parts: &[At]) -> TypeId {
        let Some(&named) = parts.first() else {
            return ANY;
        };
        let arguments = self.child(at, NodeKind::ArgumentList);
        let full = self.name(named);
        let short = self.short_name(full);
        if let Some(local) = self.local(short) {
            let value = self.now.types[local];
            self.parallel_value_call(local);

            return self.applied(value, arguments, at);
        }
        if self.tables.plain(at.file) && self.kind(named) == NodeKind::Identifier {
            // A name no function of its namespace has is the global one's.
            let called = match self.outside_global(full) {
                Some(_) => full,
                None => short,
            };

            return self.native_call(called, b"", arguments, at);
        }
        self.loose(arguments);
        // PHP# code names no function on its own.
        if !self.library(named.file) {
            self.found("non-existent-function", at);
        }

        self.unknown("a function whose types nothing declares")
    }

    /// Whether the row names `global`, which holds the functions and constants no class does.
    fn global(&mut self, at: At) -> bool {
        if self.kind(at) != NodeKind::ConstantAccess {
            return false;
        }
        let full = self.parts(at).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(full);

        self.text(short) == b"global" && self.local(short).is_none()
    }

    /// The full name of `Internal.name(…)`, a function of the engine's, which only the standard library calls.
    fn engine_function(&mut self, before: At, after: At) -> Option<Name> {
        if self.kind(before) != NodeKind::ConstantAccess {
            return None;
        }
        let named = self.parts(before).first().map_or(0, |&one| self.name(one));
        if self.text(named) != ENGINE {
            return None;
        }
        let full = [ENGINE, b"\\", self.tables.names.text(self.name(after))].concat();

        Some(self.tables.names.intern(&full))
    }

    /// The full name and the namespace of the plain PHP function `name.member(…)` calls, where `name` is a namespace.
    fn namespace_function(&mut self, before: At, after: At) -> Option<(Name, Vec<u8>)> {
        if self.kind(before) != NodeKind::ConstantAccess {
            return None;
        }
        let named = self.parts(before).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(named);
        if self.local(short).is_some() || self.class_named(short, before).is_some() {
            return None;
        }
        let namespace = self.text(named).to_vec();
        let full = [namespace.as_slice(), b"\\", self.tables.names.text(self.name(after))].concat();
        let full = self.tables.names.intern(&full);
        self.outside_global(full)?;

        Some((full, namespace))
    }

    /// A call of one of PHP's functions, as the prelude declares it.
    fn native_call(&mut self, called: Name, namespace: &[u8], arguments: Option<At>, at: At) -> TypeId {
        let Some(member) = self.outside_global(called) else {
            self.report_missing("non-existent-function", arguments, at);

            return MIXED;
        };
        self.runs(at, member, NEVER);
        let mut given = Given::new();
        let start = self.effects.made.len();
        self.given(member, arguments, &mut given, at);
        let short = self.short_name(called);
        let (class, method) =
            if namespace.is_empty() { (short, 0) } else { (self.tables.names.intern(namespace), short) };
        let method = self.text(method).to_vec();
        self.needs_line(member, at);
        if self.alone == Some(at) && self.must_use(member) {
            self.found("unused-function-call", at);
        }
        let reached = self.externed(class, &method).unwrap_or(member);
        self.ran(at, false, reached, start);
        let value = self.value_of(member);
        if value == NEVER {
            self.now.dead = true;
        }

        let value = self.apply(value, &given);

        self.provided(called, member, &given).unwrap_or(value)
    }

    /// What today's check knows of a function's result beyond what it declares, from the arguments it was given.
    fn provided(&mut self, called: Name, member: u32, given: &Given) -> Option<TypeId> {
        let argument = |checker: &mut Self, at: u32| {
            let variable = checker.types.make(Shape::Variable, (member << 8) | at, &[]);

            given.iter().find(|one| one.0 == variable).map(|one| one.1)
        };
        let first = argument(self, 0);
        let listed = |checker: &Self, of: Option<TypeId>| of.filter(|&of| checker.types.shape(of) == Shape::List);
        match self.text(called) {
            b"str_replace" | b"str_ireplace" => {
                let subject = argument(self, 2)?;

                (subject == TEXT).then_some(TEXT)
            }
            // Without `as_number`, the time is a pair of numbers.
            b"hrtime" if first.is_none_or(|first| first == FALSE) => {
                let pair = self.types.make(Shape::List, 0, &[INT]);

                Some(self.types.unite(FALSE, pair))
            }
            b"array_reverse" | b"array_slice" => listed(self, first),
            b"array_values" => {
                let first = first?;
                let held = match self.types.shape(first) {
                    Shape::List | Shape::Set => self.types.argument(first, 0),
                    Shape::Map => self.types.argument(first, 1),
                    _ => return None,
                };

                Some(self.types.make(Shape::List, 0, &[held]))
            }
            b"array_chunk" => {
                let list = listed(self, first)?;

                Some(self.types.make(Shape::List, 0, &[list]))
            }
            b"array_first" | b"array_last" => {
                let list = listed(self, first)?;
                let element = self.types.argument(list, 0);

                Some(self.types.unite(element, NULL))
            }
            b"max" | b"min" => {
                let list = listed(self, first)?;

                Some(self.types.argument(list, 0))
            }
            _ => None,
        }
    }

    /// Whether a call of `member` creates only attributes of a PHP# class, which have no effect, spec section 1.
    fn reads_attributes(&mut self, member: u32, given: &Given) -> bool {
        let creates = self.declarations.members[member as usize].attributes().to_vec();
        if !creates.into_iter().any(|one| self.short_of(one) == b"CreatesAttributes") {
            return false;
        }
        let parameter = self.types.make(Shape::Parameter, member << 8, &[]);

        given.iter().any(|&(of, asked)| {
            of == parameter
                && self.types.shape(asked) == Shape::Class
                && !self.outside.contains_key(&self.types.all[asked as usize].key)
        })
    }

    /// The name the attribute at `at` writes, without its namespace.
    fn short_of(&mut self, at: At) -> Vec<u8> {
        let written = self.child(at, NodeKind::Identifier).map_or(0, |one| self.name(one));
        let short = self.short_name(written);

        self.text(short).to_vec()
    }

    /// Refuses `new` of a class that makes no object.
    fn makes(&mut self, class: u32, at: At) {
        let declared = &self.declarations.classes[class as usize];
        let (kind, declared_at) = (declared.kind, declared.at);
        match kind {
            NodeKind::Interface => self.found("interface-instantiation", at),
            NodeKind::Enum => self.found("enum-instantiation", at),
            NodeKind::Class if (declared_at.file as usize) < self.tables.files.len() => {
                if self.modified(declared_at, b"abstract") {
                    self.found("abstract-instantiation", at);
                }
            }
            NodeKind::Class if self.outside_trait(class) => self.found("trait-instantiation", at),
            NodeKind::Class if self.outside_abstract(class) => self.found("abstract-instantiation", at),
            _ => {}
        }
    }

    fn instantiation(&mut self, at: At, parts: &[At], wanted: TypeId) -> TypeId {
        let arguments = self.child(at, NodeKind::ArgumentList);
        let written = parts
            .first()
            .copied()
            .filter(|&one| matches!(self.kind(one), NodeKind::Identifier | NodeKind::ConstantAccess));
        let own = parts.first().is_some_and(|&one| self.kind(one) == NodeKind::Keyword && !self.is_super(one));
        let valued = parts.first().copied().filter(|&one| self.kind(one) == NodeKind::Parenthesized);
        let parameter = written.and_then(|named| {
            let full = match self.kind(named) {
                NodeKind::ConstantAccess => self.name(*self.parts(named).first()?),
                _ => self.name(named),
            };
            let short = self.short_name(full);

            self.parameter_class(short, named)
        });
        let class = match written {
            _ if let Some((bound, _)) = parameter => {
                self.created_by_value(bound, at);
                Some(bound)
            }
            _ if valued.is_some() => valued.and_then(|one| self.class_of_value(one, at)),
            _ if own => Some(self.class),
            Some(named) => {
                let full = self.name(named);
                self.class_named(full, named)
            }
            None => {
                let wanted = self.types.without(wanted, NULL);
                (self.types.shape(wanted) == Shape::Class).then(|| self.types.all[wanted as usize].key)
            }
        };
        let written_class = written;
        let Some(class) = class else {
            self.loose(arguments);

            self.initializer(at, ANY, &Given::new());
            if let Some(named) = written.filter(|&one| self.kind(one) == NodeKind::Identifier) {
                let full = self.name(named);
                let short = self.short_name(full);
                let generic =
                    self.declarations.classes[self.class as usize].parameters.iter().any(|one| one.0 == short);
                let code = if generic { "invalid-class-string-expression" } else { "non-existent-class-like" };
                self.found_over(code, named);
            }

            return self.unknown("a construction of an undeclared class");
        };
        self.makes(class, at);
        self.effect_object(class, at, written_class.unwrap_or(at));
        let mut given = Given::new();
        // A type argument the code writes is fixed, so no argument of the constructor widens it.
        let open = self.written_arguments.len();
        if let Some(list) = self.child(at, NodeKind::TypeArgumentList) {
            for (number, hint) in self.parts(list).into_iter().enumerate() {
                let argument = self.hint(hint, self.class, self.member);
                let parameter = self.types.make(Shape::Parameter, 0x8000_0000 | (class << 8) | number as u32, &[]);
                self.written_arguments.push(parameter);
                given.push((parameter, argument));
                self.bounded(parameter, argument, &given, hint);
            }
        }
        let instance = self.instance(class);
        let called = self.declarations.classes[class as usize].name;
        let short = self.short_name(called);
        let written = self
            .child(at, NodeKind::ConstructorName)
            .and_then(|one| self.child(one, NodeKind::LocalIdentifier))
            .map(|one| self.name(one));
        // Plain PHP names its one constructor `__construct`.
        let named = match written {
            Some(named) => named,
            None if self.declarations.classes[class as usize].at.file as usize >= self.tables.files.len() => {
                self.tables.names.intern(b"__construct")
            }
            None => short,
        };
        let start = self.effects.made.len();
        let externed = self.externed(called, b"__construct");
        match self.find(instance, named) {
            Some((constructor, _)) => {
                self.runs(at, constructor, instance);
                if own {
                    self.built_as_self(class, constructor, at);
                }
                self.needs_line(constructor, at);
                self.given(constructor, arguments, &mut given, at);
                let takes = self.takes(arguments);
                let entry = externed.unwrap_or(constructor | effects::OWN | takes);
                self.ran(at, false, entry, start);
            }
            None => {
                // A constructor written after the class's name has to be one the class declares.
                if written.is_some() && self.sharp(class) && !self.open(class) {
                    self.found("non-existent-method", at);
                }
                self.needs_class_line(class, at);
                self.loose(arguments);
                if let Some(externed) = externed {
                    self.ran(at, false, externed, start);
                }
            }
        }
        self.initializer(at, instance, &given);
        self.required_properties(class, at);
        if written_class.is_some() {
            self.unfixed_of_class(class, &given, wanted, at);
        }
        self.written_arguments.truncate(open);
        // What `new` of a type parameter gives is one of it, not of its bound.
        if let Some((_, parameter)) = parameter {
            return parameter;
        }

        self.apply(instance, &given)
    }

    fn lambda(&mut self, parts: &[At], wanted: TypeId, asynchronous: bool) -> TypeId {
        let start = self.effects.made.len();
        let count = self.locals.len();
        let before = self.now.clone();
        self.lambdas += 1;
        // A `break` in a lambda leaves no loop around it.
        let breaks = std::mem::take(&mut self.breaks);
        let wanted = self.types.without(wanted, NULL);
        let typed = self.types.shape(wanted) == Shape::Function;
        let mut taken = vec![ANY];
        let mut body = None;
        for &part in parts {
            if self.kind(part) == NodeKind::FunctionLikeParameterList {
                for (number, parameter) in self.parts(part).into_iter().enumerate() {
                    let written = self.child(parameter, NodeKind::Hint);
                    let type_of = match written {
                        Some(hint) => self.hint(hint, self.class, self.member),
                        None if typed => self.types.argument(wanted, number + 1),
                        None if wanted == MIXED => {
                            self.found("missing-parameter-type", parameter);

                            MIXED
                        }
                        None => self.unknown("a lambda's parameter nothing types"),
                    };
                    if let Some(named) = self.child(parameter, NodeKind::DirectVariable) {
                        let called = self.name(named);
                        self.declare(called, type_of, type_of);
                        self.fix(locals::Fixed::Parameter);
                    }
                    taken.push(type_of);
                }
            } else {
                body = Some(part);
            }
        }
        self.parallel_own(asynchronous);
        let outer_waits = std::mem::replace(&mut self.waits, asynchronous);
        let mut returns = if typed { self.types.argument(wanted, 0) } else { ANY };
        if asynchronous && typed {
            let done = self.run(returns);
            let open = matches!(self.types.shape(returns), Shape::Parameter | Shape::Variable | Shape::Conditional);
            // What takes a plain value at once can't wait for one.
            if done == returns && !self.types.is_any(returns) && !open {
                if let Some(&one) = parts.last() {
                    self.found("await-outside-async", one);
                }
            }
            returns = done;
        }
        if let Some(body) = body {
            if self.kind(body) == NodeKind::Block {
                let outer = self.lambda.replace(NEVER);
                self.statement(body);
                taken[0] = self.lambda.take().unwrap_or(VOID);
                // A block that returns no value and reaches its end returns nothing.
                if taken[0] == NEVER && !self.now.dead {
                    taken[0] = VOID;
                }
                self.lambda = outer;
            } else {
                taken[0] = self.value(body, returns);
            }
        }
        if asynchronous && let Some(promise) = self.prelude(b"Sharp\\Async") {
            taken[0] = self.types.make(Shape::Class, promise, &[taken[0]]);
        }
        self.waits = outer_waits;
        self.lambdas -= 1;
        self.breaks = breaks;
        self.leave(count);
        self.restore(&before);

        let calls = self.effects.made[start.min(self.effects.made.len())..].to_vec();
        let source = self.function_source(&calls);

        self.types.make(Shape::Function, source, &taken)
    }
}
