//! Follows the objects of each class from where the program makes them to where it puts them, so a pass knows which
//! can get to code that sees a value of any type.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_statement;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;

/// Where a value goes. A collection and what it holds are one value.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Target {
    /// Nowhere: the code reads it where it stands, and forgets it.
    Nowhere,
    /// To code that sees a value of any type, as `Json.encode` does, or that this does not follow.
    Anywhere,
    /// To the local of the function.
    Local(usize, usize),
    /// To what the function returns.
    Returned(usize),
    /// To the parameter of whichever method the slot runs, and to what it returns.
    Slot(usize, usize),
    SlotReturned(usize),
    /// To the field of the family.
    Field(usize, usize),
}

pub(super) struct Moves<'program> {
    program: &'program Program,
    families: &'program [usize],
    /// The function the walk is in.
    at: usize,
    /// Each place, with the places its values come from.
    from: HashMap<Target, Vec<Target>>,
    /// Each class, with the places its new objects go to.
    made: HashMap<Target, Vec<ClassId>>,
}

impl<'program> Moves<'program> {
    /// The moves in the functions that `functions` says run.
    pub(super) fn of(program: &'program Program, families: &'program [usize], functions: &[bool]) -> Self {
        let mut moves = Self { program, families, at: 0, from: HashMap::default(), made: HashMap::default() };
        for class in &program.classes {
            for (slot, function) in class.methods.iter().enumerate() {
                let Some(function) = function else {
                    continue;
                };
                for parameter in 0..program.functions[function.0].parameters {
                    moves.goes(Target::Slot(slot, parameter), Target::Local(function.0, parameter));
                }
                moves.goes(Target::Returned(function.0), Target::SlotReturned(slot));
            }
        }
        for (id, function) in program.functions.iter().enumerate().filter(|(id, _)| functions[*id]) {
            moves.at = id;
            moves.statements(&function.body);
        }

        moves
    }

    /// Whether an object of each class can get to code that sees a value of any type, itself or in another object.
    pub(super) fn any_type(&self) -> Vec<bool> {
        let mut classes = vec![false; self.program.classes.len()];
        let mut seen: HashSet<Target> = HashSet::default();
        let mut waiting = vec![Target::Anywhere];
        while let Some(target) = waiting.pop() {
            if !seen.insert(target) {
                continue;
            }
            waiting.extend(self.from.get(&target).into_iter().flatten());
            for class in self.made.get(&target).into_iter().flatten() {
                let family = self.families[class.0];
                for (at, held) in self.program.classes.iter().enumerate() {
                    if self.families[at] == family && !std::mem::replace(&mut classes[at], true) {
                        waiting.extend((0..held.fields.len()).map(|field| Target::Field(family, field)));
                    }
                }
            }
        }

        classes
    }

    fn goes(&mut self, from: Target, to: Target) {
        if to != Target::Nowhere {
            self.from.entry(to).or_default().push(from);
        }
    }

    fn makes(&mut self, class: ClassId, to: Target) {
        if to != Target::Nowhere {
            self.made.entry(to).or_default().push(class);
        }
    }

    fn local(&self, local: Local) -> Target {
        Target::Local(self.at, local.0)
    }

    fn field(&self, class: ClassId, field: usize) -> Target {
        Target::Field(self.families[class.0], field)
    }

    fn statements(&mut self, statements: &'program [Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &'program Statement) {
        match statement {
            Statement::Set(local, value) => self.value(value, self.local(*local)),
            Statement::Evaluate(value) => self.value(value, Target::Nowhere),
            Statement::Return(Some(value)) => self.value(value, Target::Returned(self.at)),
            Statement::Append(place, value) => {
                let held = self.place(place);
                self.value(value, held);
            }
            Statement::If { condition, then, otherwise } => {
                self.value(condition, Target::Nowhere);
                self.statements(then);
                self.statements(otherwise);
            }
            Statement::Loop { condition, body, step, .. } => {
                self.value(condition, Target::Nowhere);
                self.statements(body);
                self.statements(step);
            }
            Statement::Try { body, catches, finally } => {
                self.statements(body);
                for catch in catches {
                    self.statements(&catch.body);
                }
                self.statements(finally);
            }
            _ => each_statement(statement, &mut |node| self.anywhere(node)),
        }
    }

    /// Where what is added to the collection at the place goes.
    fn place(&mut self, place: &'program Place) -> Target {
        match place {
            Place::Local(local) => self.local(*local),
            Place::Field(object, class, field) => {
                self.value(object, Target::Nowhere);

                self.field(*class, *field)
            }
            Place::Element(outer, index) => {
                self.value(index, Target::Nowhere);

                self.place(outer)
            }
        }
    }

    fn value(&mut self, value: &'program Expression, to: Target) {
        match value {
            Expression::At(_, value)
            | Expression::Called(_, value)
            | Expression::Gave(_, value)
            | Expression::Some(value)
            | Expression::Unwrap(value) => self.value(value, to),
            Expression::Local(local) => self.goes(self.local(*local), to),
            Expression::Assign(local, value) => {
                self.value(value, self.local(*local));
                self.goes(self.local(*local), to);
            }
            Expression::Then(first, second) => {
                self.value(first, Target::Nowhere);
                self.value(second, to);
            }
            Expression::Conditional(condition, then, otherwise) => {
                self.value(condition, Target::Nowhere);
                self.value(then, to);
                self.value(otherwise, to);
            }
            Expression::And(one, two)
            | Expression::Or(one, two)
            | Expression::Within(one, two)
            | Expression::Binary(_, _, one, two) => {
                self.value(one, Target::Nowhere);
                self.value(two, Target::Nowhere);
            }
            Expression::IsNull(value)
            | Expression::Unary(_, value)
            | Expression::Count(value)
            | Expression::Size(value)
            | Expression::IntToText(value)
            | Expression::Number(value, _)
            | Expression::TextLength(value) => self.value(value, Target::Nowhere),
            Expression::Join(values) | Expression::Numbers(_, values) => {
                for value in values {
                    self.value(value, Target::Nowhere);
                }
            }
            Expression::Runtime("sharp_list_addresses", _, values) => {
                for value in values {
                    self.value(value, Target::Nowhere);
                }
            }
            Expression::Runtime(_, _, values) | Expression::Given(_, _, values) => {
                for value in values {
                    self.value(value, Target::Anywhere);
                }
            }
            Expression::Boxed(_, value) | Expression::Collected(_, value) | Expression::Throw(value, _) => {
                self.value(value, Target::Anywhere);
            }
            Expression::List(_, values) => {
                for value in values {
                    self.value(value, to);
                }
            }
            Expression::Index(list, index, _) | Expression::Held(list, index, _) | Expression::Find(list, index, _) => {
                self.value(list, to);
                self.value(index, Target::Nowhere);
            }
            Expression::Allocate(class) | Expression::Case(class, _) => self.makes(*class, to),
            Expression::New(class, constructor, values) => {
                self.makes(*class, to);
                self.makes(*class, Target::Local(constructor.0, 0));
                for (at, value) in values.iter().enumerate() {
                    self.value(value, Target::Local(constructor.0, at + 1));
                }
            }
            Expression::Initialize(object, class, values) => {
                self.value(object, to);
                for (field, value) in values {
                    self.value(value, self.field(*class, *field));
                }
            }
            Expression::Field(object, class, field) => {
                self.value(object, Target::Nowhere);
                self.goes(self.field(*class, *field), to);
            }
            Expression::SetField(object, class, field, value) => {
                let held = self.field(*class, *field);
                self.value(object, Target::Nowhere);
                self.value(value, held);
                self.goes(held, to);
            }
            Expression::Call(called, values) => {
                for (at, value) in values.iter().enumerate() {
                    self.value(value, Target::Local(called.0, at));
                }
                self.goes(Target::Returned(called.0), to);
            }
            Expression::Invoke(slot, _, values) => {
                for (at, value) in values.iter().enumerate() {
                    self.value(value, Target::Slot(*slot, at));
                }
                self.goes(Target::SlotReturned(*slot), to);
            }
            _ => each(value, &mut |node| self.anywhere(node)),
        }
    }

    /// Has each value the node names go anywhere, in code this does not follow.
    fn anywhere(&mut self, node: Node<'program>) {
        let any = Target::Anywhere;
        match node {
            Node::Statement(statement) => match statement {
                Statement::Set(local, _) | Statement::Append(Place::Local(local), _) => {
                    self.goes(self.local(*local), any);
                }
                Statement::Append(place, _) | Statement::ArraySet(place, ..) | Statement::ArrayPush(place, _) => {
                    self.holds(place);
                }
                Statement::ForEach { array, key, value, .. } => {
                    for local in [Some(*array), *key, Some(*value)].into_iter().flatten() {
                        self.goes(self.local(local), any);
                    }
                }
                _ => {}
            },
            Node::Expression(value) => match value {
                Expression::Local(local)
                | Expression::Assign(local, _)
                | Expression::Replace(local, _)
                | Expression::Address(local)
                | Expression::EntryKey(_, local, _)
                | Expression::EntryValue(_, local, _)
                | Expression::Current(local, _) => self.goes(self.local(*local), any),
                Expression::Parsed(_, _, one, two) => {
                    self.goes(self.local(*one), any);
                    self.goes(self.local(*two), any);
                }
                Expression::New(class, called, values) => {
                    self.makes(*class, any);
                    self.passes(called.0, values.len() + 1);
                }
                Expression::Call(called, values) => {
                    self.passes(called.0, values.len());
                    self.goes(Target::Returned(called.0), any);
                }
                Expression::Parallel(called, values, _) => {
                    self.passes(called.0, values.len());
                    self.goes(Target::Returned(called.0), any);
                }
                Expression::Invoke(slot, _, values) => {
                    for at in 0..values.len() {
                        self.goes(Target::Slot(*slot, at), any);
                    }
                    self.goes(Target::SlotReturned(*slot), any);
                }
                Expression::Allocate(class) | Expression::Copy(class, _) | Expression::Case(class, _) => {
                    self.makes(*class, any);
                }
                Expression::Initialize(_, class, values) => {
                    for (field, _) in values {
                        self.goes(self.field(*class, *field), any);
                    }
                }
                Expression::Field(_, class, field) | Expression::SetField(_, class, field, _) => {
                    self.goes(self.field(*class, *field), any);
                }
                Expression::Mutate(_, place, ..)
                | Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::SetElement(place, ..) => self.holds(place),
                Expression::TypedJson(_, plan, local) => {
                    self.goes(self.local(*local), any);
                    for planned in &plan.classes {
                        self.makes(planned.class, any);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// Has what the collection at the place holds go anywhere.
    fn holds(&mut self, place: &'program Place) {
        let held = match place {
            Place::Local(local) => self.local(*local),
            Place::Field(_, class, field) => self.field(*class, *field),
            Place::Element(outer, _) => return self.holds(outer),
        };
        self.goes(held, Target::Anywhere);
    }

    /// Has what the first `count` parameters of the function hold go anywhere, as what they were given does.
    fn passes(&mut self, function: usize, count: usize) {
        for parameter in 0..count {
            self.goes(Target::Local(function, parameter), Target::Anywhere);
        }
    }
}
