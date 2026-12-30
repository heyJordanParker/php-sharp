//! The writes that can close no cycle, though they come after the object they write to was made.
//!
//! A value just made, with nothing in it but values as new, leads to nothing that was there before. So an object that is
//! given one can't be reached from it: `branch.next[letter] = new Branch()` grows a tree and closes no cycle. An object
//! just made that nothing else holds can be given anything, because nothing leads to it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::cycles::THIS;
use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// The locals that alone hold what was just made, and whether that leads to nothing older.
type Made = BTreeMap<usize, bool>;

/// The writes that close no cycle.
#[derive(Default)]
pub(super) struct Harmless {
    expressions: BTreeSet<*const Expression>,
    statements: BTreeSet<*const Statement>,
}

impl Harmless {
    pub(super) fn of(classes: &[Class], functions: &[Function], leaks: &BTreeSet<usize>) -> Self {
        let mut found = Self::default();
        let mut news = News { classes, functions, leaks, constructors: BTreeMap::new() };
        for function in functions {
            // The paused body of any other function holds its locals too.
            if !function.asynchronous && function.yields.is_none() {
                found.block(&mut news, function, &function.body, &mut Made::new());
            }
        }

        found
    }

    pub(super) fn has(&self, node: Node<'_>) -> bool {
        match node {
            Node::Statement(statement) => self.statements.contains(&std::ptr::from_ref(statement)),
            Node::Expression(expression) => self.expressions.contains(&std::ptr::from_ref(expression)),
            Node::Entered | Node::Left => false,
        }
    }

    fn block(&mut self, news: &mut News<'_>, function: &Function, statements: &[Statement], made: &mut Made) {
        for statement in statements {
            let whole = std::slice::from_ref(statement);
            if let Some((local, value)) = given(statement) {
                let fresh = news.makes(value, function, made, whole);
                // An assignment names the local it writes.
                let written = usize::from(!matches!(statement, Statement::Set(..)));
                let reads_itself = named(news, whole).get(&local.0).copied().unwrap_or_default() > written;
                forget(news, whole, made);
                made.remove(&local.0);
                if let Some(fresh) = fresh.filter(|_| !reads_itself) {
                    made.insert(local.0, fresh);
                }
                continue;
            }
            if let Some(write) = write(statement) {
                let fresh = news.is_fresh(write.value, function, made, whole);
                let own = write.object.filter(|local| made.contains_key(&local.0) && named(news, whole)[&local.0] == 1);
                if fresh || own.is_some() {
                    match write.node {
                        Node::Expression(expression) => {
                            self.expressions.insert(expression);
                        }
                        Node::Statement(statement) => {
                            self.statements.insert(statement);
                        }
                        Node::Entered | Node::Left => {}
                    }
                }
                let own = own.map(|local| (local.0, made[&local.0] && fresh));
                forget(news, whole, made);
                made.extend(own);
                continue;
            }
            match statement {
                Statement::If { then, otherwise, condition } => {
                    let asked = Statement::Evaluate(condition.clone());
                    forget(news, std::slice::from_ref(&asked), made);
                    self.block(news, function, then, &mut made.clone());
                    self.block(news, function, otherwise, &mut made.clone());
                }
                Statement::Loop { body, step, .. } => {
                    self.block(news, function, body, &mut Made::new());
                    self.block(news, function, step, &mut Made::new());
                }
                Statement::ForEach { body, .. } => self.block(news, function, body, &mut Made::new()),
                Statement::Try { body, catches, finally } => {
                    self.block(news, function, body, &mut Made::new());
                    for catch in catches {
                        self.block(news, function, &catch.body, &mut Made::new());
                    }
                    self.block(news, function, finally, &mut Made::new());
                }
                _ => {}
            }
            forget(news, whole, made);
        }
    }
}

struct News<'program> {
    classes: &'program [Class],
    functions: &'program [Function],
    /// The constructors that hand their object out.
    leaks: &'program BTreeSet<usize>,
    /// Whether each constructor gives its object nothing but what it was given and what it makes.
    constructors: BTreeMap<usize, bool>,
}

impl News<'_> {
    /// Whether the value is one just made, which nothing else holds, and then whether it leads to nothing older.
    fn makes(&mut self, value: &Expression, function: &Function, made: &Made, whole: &[Statement]) -> Option<bool> {
        let is_new = match bare(value) {
            Expression::New(_, constructor, _) => !self.leaks.contains(&constructor.0),
            Expression::Initialize(object, ..) => matches!(bare(object), Expression::Allocate(_)),
            Expression::Allocate(_) | Expression::List(..) | Expression::Table { .. } => true,
            _ => false,
        };

        is_new.then(|| self.is_fresh(value, function, made, whole))
    }

    /// Whether the value leads to nothing that was there before the statement, but what `made` says is as new.
    fn is_fresh(&mut self, value: &Expression, function: &Function, made: &Made, whole: &[Statement]) -> bool {
        let mut all = |values: &[&Expression]| values.iter().all(|value| self.is_fresh(value, function, made, whole));
        match value {
            Expression::At(_, value) | Expression::Then(_, value) | Expression::Boxed(_, value) => all(&[value]),
            Expression::Conditional(_, one, other) | Expression::ListJoin(_, one, other) => all(&[one, other]),
            Expression::New(_, constructor, values) => {
                all(&values.iter().collect::<Vec<_>>()) && self.keeps_only_given(constructor.0)
            }
            Expression::Initialize(object, _, values) => {
                matches!(bare(object), Expression::Allocate(_))
                    && all(&values.iter().map(|(_, value)| value).collect::<Vec<_>>())
            }
            Expression::Allocate(_) | Expression::Case(..) | Expression::Null(_) => true,
            Expression::List(_, values) => all(&values.iter().collect::<Vec<_>>()),
            Expression::Table { entries, .. } => {
                all(&entries.iter().flat_map(|(key, value)| std::iter::once(key).chain(value)).collect::<Vec<_>>())
            }
            Expression::Local(local) => {
                !function.locals[local.0].may_hold_objects()
                    || made.get(&local.0) == Some(&true) && named(self, whole).get(&local.0) == Some(&1)
            }
            value => self.holds_none(value),
        }
    }

    /// Whether the type of the value says that it holds no object.
    fn holds_none(&self, value: &Expression) -> bool {
        let of = |kind: Type| !kind.may_hold_objects();
        match value {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Unary(..)
            | Expression::Binary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Has(..)
            | Expression::Size(_)
            | Expression::Count(_)
            | Expression::TextLength(_)
            | Expression::IsNull(_)
            | Expression::IntToFloat(_)
            | Expression::FloatToInt(_) => true,
            Expression::Some(value) | Expression::Unwrap(value) | Expression::Assign(_, value) => {
                self.holds_none(bare(value))
            }
            Expression::Field(_, class, field) => of(self.classes[class.0].fields[*field]),
            Expression::Call(called, _) => self.functions[called.0].returns.is_some_and(of),
            Expression::Runtime(_, kind, _)
            | Expression::Given(_, kind, _)
            | Expression::Invoke(_, Some(kind), _)
            | Expression::Index(_, _, kind)
            | Expression::Find(_, _, kind)
            | Expression::Lookup(_, _, _, kind)
            | Expression::EntryKey(_, _, kind, _)
            | Expression::EntryValue(_, _, kind, _) => of(*kind),
            _ => false,
        }
    }

    /// Whether the constructor writes nothing to its object but its own arguments and values as new, and keeps no
    /// argument anywhere else.
    fn keeps_only_given(&mut self, constructor: usize) -> bool {
        if let Some(known) = self.constructors.get(&constructor) {
            return *known;
        }
        // One that calls itself is not known.
        self.constructors.insert(constructor, false);
        let function = &self.functions[constructor];
        let holds = |local: usize| function.locals[local].may_hold_objects();
        let mut given = vec![0; function.parameters];
        let mut written = Vec::new();
        let mut above = Vec::new();
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::Call(called, arguments)) if arguments.first() == Some(&THIS) => {
                above.push(called.0);
                written.extend(&arguments[1..]);
            }
            Node::Expression(Expression::Initialize(object, _, values)) if **object == THIS => {
                written.extend(values.iter().map(|(_, value)| value));
            }
            node => {
                if let Some(write) = written_by(node)
                    && write.object == Some(Local(0))
                {
                    written.push(write.value);
                }
            }
        });
        let mut keeps = !self.leaks.contains(&constructor);
        for value in written {
            match bare(value) {
                Expression::Local(local) if local.0 > 0 && local.0 < function.parameters => given[local.0] += 1,
                value => keeps &= self.is_fresh(value, function, &Made::new(), &[]),
            }
        }
        let names = named(self, &function.body);
        keeps &= (1..function.parameters)
            .all(|local| !holds(local) || names.get(&local).copied().unwrap_or_default() == given[local]);
        let keeps = keeps && above.into_iter().all(|above| self.keeps_only_given(above));
        self.constructors.insert(constructor, keeps);

        keeps
    }
}

/// A write of a value into an object, or into a `List`, a `Map` or a `Set`.
struct Write<'body> {
    node: Node<'body>,
    /// The local whose own field, or whose own element, is written.
    object: Option<Local>,
    value: &'body Expression,
}

/// The write the statement is.
fn write(statement: &Statement) -> Option<Write<'_>> {
    match statement {
        Statement::Evaluate(value) => written_by(Node::Expression(bare(value))),
        statement => written_by(Node::Statement(statement)),
    }
}

fn written_by(node: Node<'_>) -> Option<Write<'_>> {
    let (object, value) = match node {
        Node::Expression(Expression::SetField(object, _, _, value)) => (local_of(object), value.as_ref()),
        Node::Expression(Expression::Put(place, _, Some(value), _) | Expression::SetElement(place, _, value)) => {
            (held_by(place), value.as_ref())
        }
        Node::Statement(Statement::Append(place, value)) => (held_by(place), value),
        _ => return None,
    };

    Some(Write { node, object, value })
}

fn held_by(place: &Place) -> Option<Local> {
    match place {
        Place::Local(local) => Some(*local),
        Place::Field(object, ..) => local_of(object),
        Place::Element(outer, _) => held_by(outer),
    }
}

fn local_of(object: &Expression) -> Option<Local> {
    match bare(object) {
        Expression::Local(local) => Some(*local),
        _ => None,
    }
}

/// The local the statement gives a value, and the value.
fn given(statement: &Statement) -> Option<(Local, &Expression)> {
    match statement {
        Statement::Set(local, value) => Some((*local, value)),
        Statement::Evaluate(value) => match bare(value) {
            Expression::Assign(local, value) => Some((*local, value)),
            _ => None,
        },
        _ => None,
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The locals the statements name are held elsewhere from then on.
fn forget(news: &News<'_>, statements: &[Statement], made: &mut Made) {
    if !made.is_empty() {
        for local in named(news, statements).keys() {
            made.remove(local);
        }
    }
}

/// How often the statements name each local, but where they read a field that holds no object.
fn named(news: &News<'_>, statements: &[Statement]) -> BTreeMap<usize, usize> {
    let mut names = BTreeMap::new();
    let mut plain = BTreeSet::new();
    let mut name = |local: &Local| *names.entry(local.0).or_insert(0) += 1;
    each_in(statements, &mut |node| match node {
        Node::Expression(expression) => match expression {
            Expression::Field(object, class, field) if !news.classes[class.0].fields[*field].may_hold_objects() => {
                each(object, &mut |node| {
                    if let Node::Expression(expression @ Expression::Local(_)) = node
                        && std::ptr::eq(expression, bare(object))
                    {
                        plain.insert(std::ptr::from_ref(expression));
                    }
                });
            }
            Expression::Local(local) if !plain.contains(&std::ptr::from_ref(expression)) => name(local),
            Expression::Assign(local, _)
            | Expression::Replace(local, _)
            | Expression::Address(local)
            | Expression::Valid(local)
            | Expression::Current(local, _) => name(local),
            Expression::Parsed(_, _, one, other) => {
                name(one);
                name(other);
            }
            Expression::Mutate(_, place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..)
            | Expression::Take(place, ..)
            | Expression::SetElement(place, ..) => root(place).iter().for_each(&mut name),
            _ => {}
        },
        Node::Statement(statement) => match statement {
            Statement::Start(local) | Statement::Resume(local) => name(local),
            Statement::Clear(place, _)
            | Statement::Append(place, _)
            | Statement::ArraySet(place, ..)
            | Statement::ArrayPush(place, _)
            | Statement::ArrayIncrement(place, _) => root(place).iter().for_each(&mut name),
            Statement::Global(globals) => globals.iter().for_each(|(_, local)| name(local)),
            Statement::ForEach { array, key, value, .. } => {
                [Some(array), key.as_ref(), Some(value)].into_iter().flatten().for_each(&mut name);
            }
            Statement::Try { catches, .. } => {
                catches.iter().filter_map(|catch| catch.local.as_ref()).for_each(&mut name);
            }
            // What `made` asks is what holds the local's value, which a write of the local is not.
            _ => {}
        },
        Node::Entered | Node::Left => {}
    });

    names
}

/// The local that itself holds what the place is in.
fn root(place: &Place) -> Option<Local> {
    match place {
        Place::Local(local) => Some(*local),
        Place::Field(..) => None,
        Place::Element(outer, _) => root(outer),
    }
}
