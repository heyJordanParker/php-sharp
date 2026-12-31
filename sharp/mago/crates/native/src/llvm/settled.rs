//! Which fields of an object no code writes once its constructor ran, and which lists only the field that holds them
//! ever holds.
//!
//! `private List<bool> columns = [];` of a board is given its list as the board is made, and every method reads and
//! writes its elements alone. No other code comes to hold the list, so a write asks nothing of how many do, and a loop
//! reads where its elements are once, whatever else the loop calls. A program is compiled whole, so the compiler sees
//! each place that reads or writes a field.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use super::families;
use super::spans::EMPTY;
use super::spans::called_from_elsewhere;
use super::spans::is_of;
use super::spans::root;
use super::unused::finds_by_name;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// The object a method runs on.
const THIS: Local = Local(0);

/// sharp/runtime's functions that make a list of what a text holds.
const MADE: [&str; 6] = [
    "sharp_text_code_points",
    super::lettered::LETTERS,
    "sharp_mb_str_split",
    "sharp_byte_values",
    "sharp_str_split",
    "sharp_explode",
];

/// What is known of the program's fields.
#[derive(Default)]
pub(super) struct Settled {
    fields: HashMap<(usize, usize), Known>,
    /// Which functions run only as an object is made, whose reads of a field may find what it holds until then.
    pub makes: Vec<bool>,
}

impl Settled {
    /// What is known of the field of the family.
    pub(super) fn field(&self, family: usize, index: usize) -> Known {
        self.fields.get(&(family, index)).copied().unwrap_or_default()
    }
}

/// What is known of a field.
#[derive(Clone, Copy, Default)]
pub(super) struct Known {
    /// Whether it keeps what the constructor gave it.
    pub stays: bool,
    /// Whether some code changes the list in it, and nothing else holds that list once it is there.
    pub is_own: bool,
    /// Whether its list keeps its length once the constructor ran, and so its place.
    pub is_long: bool,
}

/// What the program does with a field.
#[derive(Clone, Copy, Default)]
struct Uses {
    named: usize,
    /// Those that give it a value, or read an element or the length of its list alone.
    known: usize,
    /// Whether some code other than a constructor gives it a value.
    is_written: bool,
    /// Whether such code changes the list in it, or how many elements that has.
    is_changed: bool,
    is_grown: bool,
    /// Whether a constructor changes the list in it.
    is_filled: bool,
}

pub(super) fn settled(program: &Program) -> Settled {
    let numbered = program.classes.iter().any(|class| class.numbered);
    if numbered || finds_by_name(program) {
        return Settled { fields: HashMap::default(), makes: vec![false; program.functions.len()] };
    }
    let families = families(&program.classes);
    let makes = constructors(program);
    let made = made(program, &families, &makes);
    let mut found = Finds {
        families,
        makes: &makes,
        this: Vec::new(),
        uses: HashMap::default(),
        leaks: HashSet::default(),
        copied: HashSet::default(),
    };
    for (id, function) in program.functions.iter().enumerate() {
        if found.function(function, makes[id]) {
            found.leaks.extend(&made[id]);
        }
    }
    let mut fields = HashMap::default();
    for (id, class) in program.classes.iter().enumerate() {
        let family = found.families[id];
        for (index, kind) in class.fields.iter().enumerate() {
            let late = class.late.iter().any(|late| late.field == index);
            let uses = found.uses.get(&(family, index)).copied().unwrap_or_default();
            let is_own = matches!(kind, Type::List(_))
                && uses.named == uses.known
                && (uses.is_changed || uses.is_filled)
                && !late
                && !found.copied.contains(&family);
            let stays = !late && !uses.is_written && !found.leaks.contains(&family) && (is_own || !uses.is_changed);
            let next = Known { stays, is_own, is_long: matches!(kind, Type::List(_)) && stays && !uses.is_grown };
            // A class above or below it has the same field.
            let held = fields.entry((family, index)).or_insert(next);
            *held = Known {
                stays: held.stays && next.stays,
                is_own: held.is_own && next.is_own,
                is_long: held.is_long && next.is_long,
            };
        }
    }

    Settled { fields, makes }
}

/// The families of the objects that each function of `makes` runs on.
fn made(program: &Program, families: &[usize], makes: &[bool]) -> Vec<HashSet<usize>> {
    let mut made: Vec<HashSet<usize>> = vec![HashSet::default(); makes.len()];
    let mut calls = Vec::new();
    for (id, function) in program.functions.iter().enumerate() {
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::New(class, constructor, _)) => {
                made[constructor.0].insert(families[class.0]);
            }
            Node::Expression(Expression::Call(called, _)) if makes[id] && makes[called.0] => calls.push((id, called.0)),
            _ => {}
        });
    }
    let mut is_new = true;
    while is_new {
        is_new = false;
        for (from, to) in &calls {
            for family in made[*from].clone() {
                is_new |= made[*to].insert(family);
            }
        }
    }

    made
}

/// Which functions run only as an object is made: the constructors, and what those alone call on the object.
fn constructors(program: &Program) -> Vec<bool> {
    let count = program.functions.len();
    // What calls each function on the object it is itself called on, and how often anything else does.
    let mut above = vec![Vec::new(); count];
    let mut others = vec![0usize; count];
    for (id, function) in program.functions.iter().enumerate() {
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::Call(called, values)) if values.first().is_some_and(is_this) => {
                above[called.0].push(id);
            }
            Node::Expression(Expression::Call(called, _) | Expression::Parallel(called, ..)) => others[called.0] += 1,
            _ => {}
        });
    }
    let open = called_from_elsewhere(program);
    let mut makes: Vec<bool> = (0..count).map(|id| !open[id] && others[id] == 0).collect();
    loop {
        let next: Vec<bool> = (0..count).map(|id| makes[id] && above[id].iter().all(|caller| makes[*caller])).collect();
        if next == makes {
            return makes;
        }
        makes = next;
    }
}

fn is_this(value: &Expression) -> bool {
    *without_site(value) == Expression::Local(THIS)
}

/// The locals that only ever hold the object a method runs on.
fn aliases(function: &Function) -> Vec<Local> {
    let (mut found, mut others) = (Vec::new(), Vec::new());
    each_in(&function.body, &mut |node| {
        let set = match node {
            Node::Expression(Expression::Assign(local, value)) => Some((*local, value.as_ref())),
            Node::Statement(Statement::Set(local, value)) => Some((*local, value)),
            _ => None,
        };
        match set {
            Some((local, value)) if is_this(value) => found.push(local),
            _ => each_written(node, &mut |local| others.push(local)),
        }
    });
    found.retain(|local| !others.contains(local) && local.0 >= function.parameters);

    found
}

/// The local that holds the object the expression gives, also where it is set just there.
fn holder(object: &Expression) -> Option<Local> {
    match without_site(object) {
        Expression::Local(local) => Some(*local),
        Expression::Assign(_, value) => holder(value),
        _ => None,
    }
}

struct Finds<'program> {
    families: Vec<usize>,
    makes: &'program [bool],
    /// The locals that hold the object the function that is read runs on.
    this: Vec<Local>,
    uses: HashMap<(usize, usize), Uses>,
    /// The families of the objects that a constructor which hands on what it makes is of.
    leaks: HashSet<usize>,
    /// Those whose objects are copied, field by field.
    copied: HashSet<usize>,
}

impl Finds<'_> {
    /// Reads what the function does with fields, and says whether one that makes an object hands it on.
    fn function(&mut self, function: &Function, makes: bool) -> bool {
        self.this = aliases(function);
        self.this.push(THIS);
        // How often the object that is made is named, and how often as the one whose field is read or written, or for
        // a local that holds it too.
        let (mut named, mut known) = (0usize, 0usize);
        let mut written = false;
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Local(local)) = node {
                named += usize::from(self.this.contains(local));
            }
            each_written(node, &mut |local| written |= local == THIS);
            match node {
                Node::Expression(Expression::Field(object, class, index)) => {
                    known += usize::from(self.is_made(object));
                    self.uses(*class, *index).named += 1;
                }
                Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => {
                    if let Expression::Field(_, class, index) = without_site(list) {
                        self.uses(*class, *index).known += 1;
                    }
                }
                Node::Statement(Statement::Set(local, value)) => {
                    known += usize::from(is_this(value) && self.this.contains(local));
                }
                Node::Expression(Expression::Call(called, values)) if self.makes[called.0] => {
                    known += usize::from(values.first().is_some_and(is_this));
                }
                // What reads the value of an assignment may come to hold it.
                Node::Statement(Statement::Evaluate(value)) => {
                    if let Expression::SetField(_, class, index, _) = without_site(value) {
                        self.uses(*class, *index).known += 1;
                    }
                }
                Node::Expression(Expression::SetField(object, class, index, _)) => {
                    let is_made = self.is_made(object);
                    known += usize::from(is_made);
                    let uses = self.uses(*class, *index);
                    uses.named += 1;
                    uses.is_written |= !(makes && is_made);
                }
                Node::Expression(Expression::Initialize(object, class, values)) => {
                    let is_new = matches!(without_site(object), Expression::Allocate(_));
                    for (index, _) in values {
                        self.uses(*class, *index).is_written |= !is_new;
                    }
                }
                Node::Expression(Expression::Copy(class, _)) => {
                    self.copied.insert(self.families[class.0]);
                }
                Node::Expression(Expression::TypedJson(_, plan, _)) => {
                    self.copied.extend(plan.classes.iter().map(|planned| self.families[planned.class.0]));
                }
                Node::Expression(Expression::SetElement(place, ..)) => {
                    known += usize::from(self.changes(place, false, makes));
                }
                Node::Expression(Expression::Mutate(symbol, place, ..)) => {
                    let grows = !symbol.starts_with("sharp_list_set_");
                    known += usize::from(self.changes(place, grows, makes));
                }
                Node::Statement(Statement::Append(place, _)) => known += usize::from(self.changes(place, true, makes)),
                Node::Expression(Expression::Put(place, ..) | Expression::Remove(place, ..)) => {
                    known += usize::from(self.replaces(place, makes));
                }
                Node::Statement(
                    Statement::Clear(place)
                    | Statement::ArraySet(place, ..)
                    | Statement::ArrayPush(place, _)
                    | Statement::ArrayIncrement(place, _),
                ) => known += usize::from(self.replaces(place, makes)),
                _ => {}
            }
        });

        makes && (named != known || written)
    }

    /// Whether the object is the one the function runs on.
    fn is_made(&self, object: &Expression) -> bool {
        holder(object).is_some_and(|local| self.this.contains(&local))
    }

    fn uses(&mut self, class: ClassId, index: usize) -> &mut Uses {
        self.uses.entry((self.families[class.0], index)).or_default()
    }

    /// Notes that what is in the field at the place, if it is one, is changed, and says whether it is this object's.
    fn replaces(&mut self, place: &Place, makes: bool) -> bool {
        let Place::Field(object, class, index) = root(place) else {
            return false;
        };
        let is_made = self.is_made(object);
        self.uses(*class, *index).is_written |= !(makes && is_made);

        is_made
    }

    /// Notes that the list in the field at the place, if it is one, is changed, and says whether it is this object's.
    fn changes(&mut self, place: &Place, grows: bool, makes: bool) -> bool {
        let Place::Field(object, class, index) = root(place) else {
            return false;
        };
        let is_made = self.is_made(object);
        let is_outer = matches!(place, Place::Field(..));
        let uses = self.uses(*class, *index);
        if makes && is_made {
            uses.is_filled = true;
        } else {
            uses.is_changed = true;
            uses.is_grown |= grows && is_outer;
        }

        is_made
    }
}

/// Whether the expression makes a list that nothing else holds.
pub(super) fn is_new(value: &Expression) -> bool {
    match without_site(value) {
        Expression::List(..) => true,
        Expression::Unwrap(value) | Expression::Some(value) => is_new(value),
        Expression::Runtime(symbol, ..) => is_of(symbol, &EMPTY) || is_of(symbol, &MADE),
        _ => false,
    }
}
