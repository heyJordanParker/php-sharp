//! Holds the characters of a text that a list keeps as their numbers, as [`letters`](super::letters) says them.
//!
//! `this.letters = text.characters();` of a lexer makes a list of a text for each character, and counts a holder of each
//! as it is made, read and let go of. Where the program only asks how many there are and reads one at a time, the list
//! holds a number for each, and code that reads one asks the number. The pass follows each list from local to parameter,
//! field and result through the whole program. One use that this doesn't know has the lists it reaches stay as they were.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::is_quiet;
use super::borrow::without_site;
use super::families;
use super::laid::shows;
use super::letters;
use super::spans::called_from_elsewhere;
use super::spans::root;
use super::unused::finds_by_name;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The list of the numbers of the characters of a text.
pub(super) const LETTERS: &str = "sharp_text_letters";
const TEXTS: Type = Type::List(Element::Counted);

/// Has each list of characters that only this pass' uses reach hold numbers.
pub(super) fn with_lettered(program: &mut Program, known: &letters::Known) {
    let Some(source) = known.characters else {
        return;
    };
    if finds_by_name(program) || shows(program) {
        return;
    }
    let mut lists = Lists::of(program, source);
    lists.walk();
    let is_held: Vec<bool> = (0..lists.above.len()).map(|place| lists.holds(place)).collect();
    if !is_held.contains(&true) {
        return;
    }
    let fields: HashMap<(usize, usize), bool> =
        lists.fields.iter().map(|(field, place)| (*field, is_held[*place])).collect();
    let sources: HashSet<*const Expression> =
        lists.sources.iter().filter(|(_, place)| is_held[*place]).map(|(call, _)| *call).collect();
    let results: Vec<bool> = lists.returns.iter().map(|place| is_held[*place]).collect();
    let (starts, families) = (lists.starts, lists.families);
    for (id, class) in program.classes.iter_mut().enumerate() {
        for (index, kind) in class.fields.iter_mut().enumerate() {
            if fields.get(&(families[id], index)) == Some(&true) {
                *kind = Type::List(Element::Word);
            }
        }
    }
    for (id, function) in program.functions.iter_mut().enumerate() {
        let own = &is_held[starts[id]..starts[id] + function.locals.len()];
        for (kind, is_held) in function.locals.iter_mut().zip(own) {
            if *is_held {
                *kind = Type::List(Element::Word);
            }
        }
        if results[id] {
            function.returns = Some(Type::List(Element::Word));
        }
        let mut locals = std::mem::take(&mut function.locals);
        let mut reads =
            Reads { known, locals: &mut locals, own, fields: &fields, families: &families, sources: &sources };
        walk::statements(&mut function.body, &mut reads);
        function.locals = locals;
    }
}

/// The places of the program that hold a list of what is counted, as sets of those that one list can reach.
struct Lists<'program> {
    program: &'program Program,
    families: Vec<usize>,
    /// The function that gives the characters of a text.
    source: usize,
    /// The place of the first local of each function. Those of the others follow it.
    starts: Vec<usize>,
    returns: Vec<usize>,
    fields: HashMap<(usize, usize), usize>,
    above: Vec<usize>,
    /// Whether the lists of the place are of characters, and whether some code holds or gives one in another way.
    is_source: Vec<bool>,
    is_other: Vec<bool>,
    /// How often each place is named, and how often in a way the pass knows.
    named: Vec<usize>,
    known: Vec<usize>,
    /// The calls that give the characters of a text, with the place each list goes to.
    sources: Vec<(*const Expression, usize)>,
    at: usize,
}

impl<'program> Lists<'program> {
    fn of(program: &'program Program, source: usize) -> Self {
        let families = families(&program.classes);
        let mut count = 0;
        let mut place = || {
            count += 1;

            count - 1
        };
        let starts: Vec<usize> = program
            .functions
            .iter()
            .map(|function| {
                let first = place();
                (1..function.locals.len()).for_each(|_| {
                    place();
                });

                if function.locals.is_empty() { first + 1 } else { first }
            })
            .collect();
        let returns: Vec<usize> = program.functions.iter().map(|_| place()).collect();
        let mut fields = HashMap::default();
        for (id, class) in program.classes.iter().enumerate() {
            for index in 0..class.fields.len() {
                fields.entry((families[id], index)).or_insert_with(&mut place);
            }
        }
        let mut lists = Self {
            program,
            families,
            source,
            starts,
            returns,
            fields,
            above: (0..count).collect(),
            is_source: vec![false; count],
            is_other: vec![false; count],
            named: vec![0; count],
            known: vec![0; count],
            sources: Vec::new(),
            at: 0,
        };
        for (id, is_open) in called_from_elsewhere(program).into_iter().enumerate() {
            let parameters = program.functions[id].parameters;
            if is_open || id == source {
                (0..parameters).for_each(|local| lists.is_other[lists.starts[id] + local] = true);
                lists.is_other[lists.returns[id]] = true;
            }
        }
        for (id, class) in program.classes.iter().enumerate() {
            for (index, kind) in class.fields.iter().enumerate() {
                let is_late = class.late.iter().any(|late| late.field == index);
                if *kind != TEXTS || is_late {
                    let place = lists.fields[&(lists.families[id], index)];
                    lists.is_other[place] = true;
                }
            }
        }

        lists
    }

    fn find(&self, mut place: usize) -> usize {
        while self.above[place] != place {
            place = self.above[place];
        }

        place
    }

    fn join(&mut self, one: usize, two: usize) {
        let (one, two) = (self.find(one), self.find(two));
        if one != two {
            self.above[two] = one;
            self.is_source[one] |= self.is_source[two];
            self.is_other[one] |= self.is_other[two];
            self.named[one] += self.named[two];
            self.known[one] += self.known[two];
        }
    }

    /// Whether the lists of the place become lists of numbers.
    fn holds(&self, place: usize) -> bool {
        let place = self.find(place);

        self.is_source[place] && !self.is_other[place] && self.named[place] == self.known[place]
    }

    fn local(&self, local: Local) -> usize {
        self.starts[self.at] + local.0
    }

    /// The place whose list the expression reads.
    fn place(&self, value: &Expression) -> Option<usize> {
        match without_site(value) {
            Expression::Local(local) if self.program.functions[self.at].locals[local.0] == TEXTS => {
                Some(self.local(*local))
            }
            Expression::Field(_, class, index) if self.program.classes[class.0].fields[*index] == TEXTS => {
                self.fields.get(&(self.families[class.0], *index)).copied()
            }
            _ => None,
        }
    }

    fn knows(&mut self, place: usize) {
        let place = self.find(place);
        self.known[place] += 1;
    }

    /// Follows the value to the place.
    fn goes(&mut self, value: &'program Expression, to: usize) {
        if let Some(from) = self.place(value) {
            self.knows(from);
            self.join(from, to);
            return;
        }
        let to = self.find(to);
        match without_site(value) {
            call @ Expression::Call(called, _) if called.0 == self.source => {
                self.is_source[to] = true;
                self.sources.push((std::ptr::from_ref(call), to));
            }
            Expression::Call(called, _) if self.program.functions[called.0].returns == Some(TEXTS) => {
                self.knows(self.returns[called.0]);
                self.join(self.returns[called.0], to);
            }
            _ => self.is_other[to] = true,
        }
    }

    fn passes(&mut self, called: usize, first: usize, values: &'program [Expression]) {
        for (place, value) in values.iter().enumerate() {
            if self.program.functions[called].locals.get(first + place) == Some(&TEXTS) {
                self.goes(value, self.starts[called] + first + place);
            }
        }
    }

    fn walk(&mut self) {
        let program = self.program;
        for (id, function) in program.functions.iter().enumerate() {
            self.at = id;
            each_in(&function.body, &mut |node| self.node(node));
        }
    }

    fn node(&mut self, node: Node<'program>) {
        let mut names = Vec::new();
        each_named(node, &mut |local| names.push(self.local(local)));
        match node {
            Node::Statement(statement) => match statement {
                Statement::Set(local, value) if self.is_texts(*local) => {
                    self.knows(self.local(*local));
                    self.goes(value, self.local(*local));
                }
                // What reads the value of an assignment may hold the list in another way.
                Statement::Evaluate(value) => match without_site(value) {
                    Expression::Assign(local, _) => self.knows(self.local(*local)),
                    Expression::SetField(_, class, index, _) => self.knows(self.field(*class, *index)),
                    _ => {}
                },
                Statement::Return(Some(value)) if self.program.functions[self.at].returns == Some(TEXTS) => {
                    self.goes(value, self.returns[self.at]);
                }
                Statement::Clear(place)
                | Statement::Append(place, _)
                | Statement::ArraySet(place, ..)
                | Statement::ArrayPush(place, _)
                | Statement::ArrayIncrement(place, _) => names.extend(self.changed(place)),
                _ => {}
            },
            Node::Expression(value) => match value {
                Expression::Assign(local, value) if self.is_texts(*local) => self.goes(value, self.local(*local)),
                Expression::Field(_, class, index) => names.push(self.field(*class, *index)),
                Expression::SetField(_, class, index, value) => {
                    names.push(self.field(*class, *index));
                    self.gives(value, *class, *index);
                }
                Expression::Initialize(_, class, values) => {
                    for (index, value) in values {
                        self.gives(value, *class, *index);
                    }
                }
                Expression::Index(list, _, Type::Text) | Expression::Count(list) => {
                    if let Some(place) = self.place(list) {
                        self.knows(place);
                    }
                }
                Expression::Call(called, values) => {
                    names.push(self.returns[called.0]);
                    self.passes(called.0, 0, values);
                }
                Expression::New(_, constructor, values) => self.passes(constructor.0, 1, values),
                Expression::Parallel(called, values, _) => {
                    let first = self.starts[called.0];
                    (first..first + values.len()).for_each(|place| self.leaves(place));
                }
                Expression::Mutate(_, place, ..)
                | Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::SetElement(place, ..) => names.extend(self.changed(place)),
                _ => {}
            },
            _ => {}
        }
        for place in names {
            let place = self.find(place);
            self.named[place] += 1;
        }
    }

    fn is_texts(&self, local: Local) -> bool {
        self.program.functions[self.at].locals[local.0] == TEXTS
    }

    fn field(&self, class: ClassId, index: usize) -> usize {
        self.fields[&(self.families[class.0], index)]
    }

    fn gives(&mut self, value: &'program Expression, class: ClassId, index: usize) {
        if self.program.classes[class.0].fields[index] == TEXTS {
            self.goes(value, self.field(class, index));
        }
    }

    fn leaves(&mut self, place: usize) {
        let place = self.find(place);
        self.is_other[place] = true;
    }

    /// The field whose list the code changes at the place.
    fn changed(&self, place: &Place) -> Option<usize> {
        match root(place) {
            Place::Field(_, class, index) => Some(self.field(*class, *index)),
            _ => None,
        }
    }
}

/// Reads each number where the program reads a character of a list that holds numbers.
struct Reads<'all> {
    known: &'all letters::Known,
    locals: &'all mut Vec<Type>,
    /// Which locals of the function hold such a list, and which fields of the program.
    own: &'all [bool],
    fields: &'all HashMap<(usize, usize), bool>,
    families: &'all [usize],
    /// The calls that make such a list.
    sources: &'all HashSet<*const Expression>,
}

impl Reads<'_> {
    /// Whether the expression reads a character of such a list.
    fn is_read(&self, value: &Expression) -> bool {
        let Expression::Index(list, _, Type::Text) = without_site(value) else {
            return false;
        };
        match without_site(list) {
            Expression::Local(local) => self.own.get(local.0) == Some(&true),
            Expression::Field(_, class, index) => {
                self.fields.get(&(self.families[class.0], *index)).copied().unwrap_or(false)
            }
            _ => false,
        }
    }

    /// The part of the expression that is such a character, of which the expression asks what its number says.
    fn asked<'found>(&self, found: &'found mut Expression) -> Option<&'found mut Expression> {
        let part = match found {
            Expression::Call(called, values) => {
                let first = values.first_mut()?;
                if self.known.asks_one(*called) {
                    first
                } else if self.known.unwraps_one(*called)
                    && let Expression::Call(parse, values) = inside(first)
                    && self.known.parses(*parse)
                {
                    values.first_mut()?
                } else {
                    return None;
                }
            }
            Expression::Binary(Binary::Equal | Binary::NotEqual, Type::Text, left, right) => {
                let is_first = self.is_read(left);
                // The other side is worked out first, so nothing in between may change it.
                if !is_first && !is_before(left, right) {
                    return None;
                }

                if is_first { left } else { right }
            }
            Expression::Then(first, second) => match (&mut **first, &**second) {
                (Expression::Assign(_, source), Expression::Conditional(..)) => source,
                _ => return None,
            },
            _ => return None,
        };

        self.is_read(part).then_some(part)
    }
}

/// Whether it makes no difference that the character, on the right, is read before the text on the left.
fn is_before(left: &Expression, right: &Expression) -> bool {
    match (without_site(left), without_site(right)) {
        (Expression::Text(_), _) => true,
        (Expression::Local(_), Expression::Index(_, index, _)) => is_quiet(index),
        _ => false,
    }
}

/// The expression without the site around it.
fn inside(value: &mut Expression) -> &mut Expression {
    match value {
        Expression::At(_, value) => inside(value),
        value => value,
    }
}

impl Change for Reads<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if self.sources.contains(&std::ptr::from_ref(found))
            && let Expression::Call(_, values) = found
        {
            let mut values = std::mem::take(values);
            for value in &mut values {
                walk::expression(value, self);
            }
            *found = Expression::Runtime(LETTERS, Type::List(Element::Word), values);

            return true;
        }
        let letter = Local(self.locals.len());
        if let Some(part) = self.asked(found) {
            self.locals.push(Type::Int);
            let mut number = std::mem::replace(part, Expression::Local(letter));
            if let Expression::Index(_, index, kind) = inside(&mut number) {
                *kind = Type::Int;
                walk::expression(index, self);
            }
            let mut asks = std::mem::replace(found, Expression::Bool(false));
            // The character is now one that a local holds as its number.
            walk::expression(&mut asks, self);
            letters::with_number(&mut asks, letter, self.known, self.locals);
            *found = Expression::Then(Box::new(Expression::Assign(letter, Box::new(number))), Box::new(asks));

            return true;
        }
        if self.is_read(found)
            && let Expression::Index(_, index, kind) = found
        {
            walk::expression(index, self);
            *kind = Type::Int;
            let number = std::mem::replace(found, Expression::Bool(false));
            *found = Expression::Runtime(letters::TEXT, Type::Text, vec![number]);

            return true;
        }

        false
    }
}
