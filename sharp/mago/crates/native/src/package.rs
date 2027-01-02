//! Joins the classes and functions the PHP front wrote for a project's plain PHP packages to those of the PHP#
//! program, which come first.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::front::{PlainChild, PlainInterface, PlainMade, PlainMember};
use crate::mir::Catch;
use crate::mir::Class;
use crate::mir::ClassCheck;
use crate::mir::ClassId;
use crate::mir::Exception;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Item;
use crate::mir::Json;
use crate::mir::JsonRead;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Taken;
use crate::mir::Type;

/// How far what the PHP front numbered from zero moves in the program that holds it after the PHP# program.
#[derive(Debug, Clone, Copy)]
pub struct Offsets<'links> {
    pub classes: usize,
    pub functions: usize,
    /// The slots of the tables, which the PHP# program's classes number first.
    pub slots: usize,
    /// How many classes are moved, whose tags are the only ones that move.
    pub count: usize,
    /// The functions of the packages, which a call the program of PHP# writes by name is joined to.
    pub links: Option<&'links [Linked]>,
    /// The first number and the classes of plain PHP, which a `catch` of the program of PHP# names.
    pub caught: Option<(usize, &'links [Class])>,
}

/// A function of a package that a program of PHP# calls.
#[derive(Debug, Clone)]
pub struct Linked {
    /// The lowercase name of the class and method, as `class::method`.
    pub name: Vec<u8>,
    pub id: FunctionId,
    pub parameters: Vec<Type>,
    pub returns: Option<Type>,
    /// What each parameter after the first takes when a call leaves it out.
    pub defaults: Vec<Option<Expression>>,
    /// Whether a call by the name of the class and the method runs this function whatever class the object has: it is
    /// a method of objects, whose parameters are each passed by value and are not gathered, and no class that extends
    /// the class declares the method again.
    pub direct: bool,
}

impl Offsets<'_> {
    fn class(self, class: &mut ClassId) {
        class.0 += self.classes;
    }

    fn classes(self, classes: &mut [ClassId]) {
        for class in classes {
            self.class(class);
        }
    }

    fn function(self, function: &mut FunctionId) {
        function.0 += self.functions;
    }

    /// A tag of an exception class of the program, which the built-in ones come before.
    fn tag(self, tag: &mut u64) {
        let first = Exception::ALL.len() as u64;
        if (first..first + self.count as u64).contains(tag) {
            *tag += self.classes as u64;
        }
    }
}

/// Moves each class, and each function, by `offsets`.
pub fn shift(classes: &mut [Class], functions: &mut [Function], offsets: Offsets<'_>) {
    for class in classes {
        shift_class(class, offsets);
    }
    for function in functions {
        statements(&mut function.body, offsets);
    }
}

fn shift_class(class: &mut Class, offsets: Offsets<'_>) {
    let mut methods = vec![None; offsets.slots];
    methods.append(&mut class.methods);
    class.methods = methods;
    for method in class.methods.iter_mut().flatten() {
        offsets.function(method);
    }
    let words = class.properties.iter_mut().flat_map(|held| [held.word.as_mut(), held.set.as_mut()]).flatten();
    for function in class.writes.iter_mut().chain(words) {
        offsets.function(function);
    }
    if let Some((one, two)) = &mut class.keyed {
        offsets.function(one);
        offsets.function(two);
    }
    for (_, function) in &mut class.inherited {
        offsets.function(function);
    }
    for (function, _) in &mut class.restricted {
        offsets.function(function);
    }
    for (function, taken) in &mut class.signatures {
        offsets.function(function);
        for taken in taken {
            shift_taken(taken, offsets);
        }
    }
    if let Some(json) = &mut class.json {
        shift_json(json, offsets);
    }
}

fn shift_json(json: &mut Json<JsonRead>, offsets: Offsets<'_>) {
    let reads: Vec<&mut JsonRead> = match json {
        Json::Value(read) | Json::Secret(read) => vec![read],
        Json::Object { fields, .. } => fields.iter_mut().map(|member| &mut member.held).collect(),
    };
    for read in reads {
        if let JsonRead::Call(function) = read {
            offsets.function(function);
        }
    }
}

fn shift_taken(taken: &mut Taken, offsets: Offsets<'_>) {
    if let Some(default) = &mut taken.default {
        expression(default, offsets);
    }
    if let Some(ClassCheck { classes, .. }) = &mut taken.object {
        offsets.classes(classes);
    }
}

fn statements(list: &mut [Statement], offsets: Offsets<'_>) {
    for found in list {
        statement(found, offsets);
    }
}

fn parts(list: &mut [Part], offsets: Offsets<'_>) {
    for part in list {
        if let Part::Int(value) | Part::Value(value) = part {
            expression(value, offsets);
        }
    }
}

fn catches(list: &mut [Catch], offsets: Offsets<'_>) {
    for catch in list {
        for tag in &mut catch.types {
            offsets.tag(tag);
        }
        if let Some((first, classes)) = offsets.caught {
            for name in catch.plain.drain(..) {
                for (at, class) in classes.iter().enumerate() {
                    if class.spelled().eq_ignore_ascii_case(&name)
                        || class.above.iter().any(|held| held.eq_ignore_ascii_case(&name))
                    {
                        catch.types.push(Exception::tag_of(ClassId(first + at)));
                    }
                }
            }
        }
        statements(&mut catch.body, offsets);
    }
}

fn statement(found: &mut Statement, offsets: Offsets<'_>) {
    match found {
        Statement::Yield(value) | Statement::Set(_, value) | Statement::Evaluate(value) | Statement::Throw(value) => {
            expression(value, offsets);
        }
        Statement::Frame(one, two) | Statement::Message(one, two) => {
            expression(one, offsets);
            expression(two, offsets);
        }
        Statement::Reframe(value) => expression(value, offsets),
        Statement::Instance
        | Statement::Shown(_)
        | Statement::Inline(_)
        | Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_) => {}
        Statement::ForEach { body, .. } => statements(body, offsets),
        Statement::Write(list) | Statement::WriteLine(list) | Statement::Respond(list) => parts(list, offsets),
        Statement::If { condition, then, otherwise } => {
            expression(condition, offsets);
            statements(then, offsets);
            statements(otherwise, offsets);
        }
        Statement::Loop { condition, body, step, .. } => {
            expression(condition, offsets);
            statements(body, offsets);
            statements(step, offsets);
        }
        Statement::Return(value) => {
            if let Some(value) = value {
                expression(value, offsets);
            }
        }
        Statement::Record { line, value, .. } => {
            expression(line, offsets);
            expression(value, offsets);
        }
        Statement::Clear(held, _) => place(held, offsets),
        Statement::Append(held, value) | Statement::ArrayPush(held, value) | Statement::ArrayIncrement(held, value) => {
            place(held, offsets);
            expression(value, offsets);
        }
        Statement::ArraySet(held, key, value) => {
            place(held, offsets);
            expression(key, offsets);
            expression(value, offsets);
        }
        Statement::Try { body, catches: found, finally } => {
            statements(body, offsets);
            catches(found, offsets);
            statements(finally, offsets);
        }
    }
}

fn place(held: &mut Place, offsets: Offsets<'_>) {
    match held {
        Place::Local(_) => {}
        Place::Field(object, class, _) => {
            expression(object, offsets);
            offsets.class(class);
        }
        Place::Element(outer, index) => {
            place(outer, offsets);
            expression(index, offsets);
        }
    }
}

fn each(values: &mut [Expression], offsets: Offsets<'_>) {
    for value in values {
        expression(value, offsets);
    }
}

fn expression(found: &mut Expression, offsets: Offsets<'_>) {
    if let (Expression::Runtime("plain call", _, values), Some(links)) = (&mut *found, offsets.links) {
        each(values, offsets);
        *found = plain_call(std::mem::take(values), links);

        return;
    }
    if let (Expression::Runtime(symbol @ ("link new" | "link call"), _, values), Some(links)) =
        (&mut *found, offsets.links)
    {
        each(values, offsets);
        let method = if *symbol == "link new" { 1 } else { 2 };
        let named = |at: usize| match values.get(at) {
            Some(Expression::Text(text)) => text.to_ascii_lowercase(),
            _ => Vec::new(),
        };
        let wanted = if method == 1 {
            [named(0), b"::new object".to_vec()].concat()
        } else {
            [named(0), b"::".to_vec(), named(1)].concat()
        };
        let linked =
            links.iter().find(|held| held.name == wanted || held.name.starts_with(&[wanted.clone(), vec![0]].concat()));
        let Some(linked) = linked else {
            return;
        };
        let mut passed: Vec<Expression> = values.drain(method..).collect();
        for (at, value) in passed.iter_mut().enumerate().skip(1) {
            let kind = linked.parameters.get(at).copied().unwrap_or(Type::Mixed);
            if kind != Type::Mixed {
                *value = Expression::Unboxed(kind, Box::new(std::mem::replace(value, Expression::Pause)));
            }
        }
        let first = linked.parameters.len().saturating_sub(linked.defaults.len());
        for at in passed.len()..linked.parameters.len() {
            let Some(Some(default)) = at.checked_sub(first).and_then(|at| linked.defaults.get(at)) else {
                break;
            };
            passed.push(default.clone());
        }
        // What the call leaves out and no default gives is PHP's error where the call runs, which no program that
        // runs it makes, so each is left as nothing of its type.
        for kind in linked.parameters.iter().skip(passed.len()) {
            passed.push(match kind {
                Type::Int => Expression::Int(0),
                Type::Float => Expression::Float(0.0),
                Type::Bool => Expression::Bool(false),
                Type::Text => Expression::Text(Vec::new()),
                kind => Expression::Null(*kind),
            });
        }
        let call = Expression::Call(linked.id, passed);
        *found = match linked.returns {
            None => Expression::Then(Box::new(call), Box::new(Expression::Null(Type::Mixed))),
            Some(Type::Mixed) => call,
            Some(kind) => Expression::Boxed(kind, Box::new(call)),
        };

        return;
    }
    match found {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Local(_)
        | Expression::Facts
        | Expression::Address(_)
        | Expression::Pause
        | Expression::Valid(_)
        | Expression::Current(..)
        | Expression::Null(_) => {}
        Expression::Allocate(class) | Expression::Case(class, _) | Expression::Statics(class) => offsets.class(class),
        Expression::Join(values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::Foreign(_, _, _, values)
        | Expression::List(_, values) => each(values, offsets),
        Expression::Invoke(slot, _, values) => {
            *slot += offsets.slots;
            each(values, offsets);
        }
        Expression::Value(flat, function, values) => {
            flat.class += offsets.classes;
            offsets.function(function);
            each(values, offsets);
        }
        Expression::Fields(flat, from, values) => {
            flat.class += offsets.classes;
            if let Some(from) = from {
                expression(from, offsets);
            }
            for (_, value) in values {
                expression(value, offsets);
            }
        }
        Expression::New(class, function, values) => {
            offsets.class(class);
            offsets.function(function);
            each(values, offsets);
        }
        Expression::Call(function, values) => {
            offsets.function(function);
            each(values, offsets);
        }
        Expression::Sorted(function, _, list, by) => {
            function.0 += offsets.functions;
            expression(list, offsets);
            expression(by, offsets);
        }
        Expression::Parallel(function, values, count) => {
            offsets.function(function);
            each(values, offsets);
            expression(count, offsets);
        }
        Expression::Copy(class, value)
        | Expression::Field(value, class, _)
        | Expression::IsWritten(value, class, _) => {
            offsets.class(class);
            expression(value, offsets);
        }
        Expression::Initialize(object, class, values) => {
            expression(object, offsets);
            offsets.class(class);
            for (_, value) in values {
                expression(value, offsets);
            }
        }
        Expression::SetField(one, class, _, two) | Expression::Locked(one, class, two) => {
            offsets.class(class);
            expression(one, offsets);
            expression(two, offsets);
        }
        Expression::Instance(value, classes, ..) | Expression::IsOf(classes, value) => {
            offsets.classes(classes);
            expression(value, offsets);
        }
        Expression::ThrownIs(tags, value) => {
            for tag in tags {
                offsets.tag(tag);
            }
            expression(value, offsets);
        }
        Expression::IntToText(value)
        | Expression::Assign(_, value)
        | Expression::Replace(_, value)
        | Expression::Unary(_, value)
        | Expression::ClassOf(value)
        | Expression::Throw(value, _)
        | Expression::Await(value, _)
        | Expression::Wait(value)
        | Expression::Begin(value)
        | Expression::Poll(value)
        | Expression::Failed(value)
        | Expression::Taken(value, _)
        | Expression::Cancel(value)
        | Expression::Origin(value)
        | Expression::Exception(_, value)
        | Expression::ExceptionMessage(value)
        | Expression::ExceptionPrevious(value)
        | Expression::ExceptionClass(value)
        | Expression::Boxed(_, value)
        | Expression::Some(value)
        | Expression::Unwrap(value)
        | Expression::Part(value, _)
        | Expression::Small(_, value)
        | Expression::Whole(_, value)
        | Expression::IsNull(value)
        | Expression::Collected(_, value)
        | Expression::Parsed(_, value, ..)
        | Expression::IsKind(_, value)
        | Expression::Unboxed(_, value)
        | Expression::Size(value)
        | Expression::Places(value)
        | Expression::Keys(value, ..)
        | Expression::Values(value, ..)
        | Expression::Count(value)
        | Expression::At(_, value)
        | Expression::Called(_, value)
        | Expression::Gave(_, value)
        | Expression::IntToFloat(value)
        | Expression::ArrayCount(value)
        | Expression::TextLength(value)
        | Expression::Cast(_, value)
        | Expression::Load(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => expression(value, offsets),
        Expression::Then(one, two)
        | Expression::Binary(_, _, one, two)
        | Expression::And(one, two)
        | Expression::Store(_, one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Index(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::IsGone(one, two, _)
        | Expression::EntryKey(one, two, ..)
        | Expression::EntryValue(one, two, ..)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            expression(one, offsets);
            expression(two, offsets);
        }
        Expression::Conditional(one, two, three) | Expression::Within(one, two, three) => {
            expression(one, offsets);
            expression(two, offsets);
            expression(three, offsets);
        }
        Expression::Mutate(_, held, values, _) => {
            place(held, offsets);
            each(values, offsets);
        }
        Expression::Named(name, values) => {
            expression(name, offsets);
            each(values, offsets);
        }
        Expression::Around(before, value, after) => {
            statements(before, offsets);
            expression(value, offsets);
            statements(after, offsets);
        }
        Expression::Leave(inner, _) => statement(inner, offsets),
        Expression::SetElement(held, index, value) => {
            place(held, offsets);
            expression(index, offsets);
            expression(value, offsets);
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                expression(key, offsets);
                if let Some(value) = value {
                    expression(value, offsets);
                }
            }
        }
        Expression::Put(held, key, value, _) => {
            place(held, offsets);
            expression(key, offsets);
            if let Some(value) = value {
                expression(value, offsets);
            }
        }
        Expression::Remove(held, key, _) | Expression::Take(held, key, ..) => {
            place(held, offsets);
            expression(key, offsets);
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => expression(value, offsets),
                    Item::At(key, value) => {
                        expression(key, offsets);
                        expression(value, offsets);
                    }
                }
            }
        }
    }
}

/// A call of the method of a class of the packages on an object, as a call of its function when no object of any class
/// runs another, and each value the call passes is of the type the function takes. Else the call by the method's name.
fn plain_call(mut values: Vec<Expression>, links: &[Linked]) -> Expression {
    let text = |at: usize| match values.get(at) {
        Some(Expression::Text(text)) => text.to_ascii_lowercase(),
        _ => Vec::new(),
    };
    let mut wanted = [text(0), b"::".to_vec(), text(1)].concat();
    // A plain class's `__toString` is its `toString` in a program of PHP#.
    let own = |name: &[u8]| links.iter().any(|held| held.name == name);
    if text(1) == b"tostring" && !own(&wanted) {
        let shown = [text(0), b"::__tostring".to_vec()].concat();
        if own(&shown) {
            wanted = shown;
            values[1] = Expression::Text(b"__toString".to_vec());
        }
    }
    let overloaded = [wanted.clone(), vec![0]].concat();
    let mut found = links.iter().filter(|held| held.name == wanted || held.name.starts_with(&overloaded));
    let linked = found.next().filter(|held| held.direct && found.next().is_none());
    let name = values.get(1).cloned().unwrap_or(Expression::Null(Type::Mixed));
    let mut passed: Vec<Expression> = values.drain(2..).collect();
    let direct = linked.and_then(|linked| {
        let parameters = linked.parameters.get(1..)?;
        let given = passed.len().checked_sub(1)?;
        if given > parameters.len() {
            return None;
        }
        let mut calls = Vec::with_capacity(parameters.len() + 1);
        calls.push(passed[0].clone());
        for (value, kind) in passed[1..].iter().zip(parameters) {
            calls.push(match (kind, value) {
                (Type::Mixed, value) => value.clone(),
                (kind, Expression::Boxed(held, inner)) if held == kind => (**inner).clone(),
                _ => return None,
            });
        }
        for at in given..parameters.len() {
            calls.push(linked.defaults.get(at).cloned().flatten()?);
        }
        let call = Expression::Call(linked.id, calls);

        Some(match linked.returns {
            None => Expression::Then(Box::new(call), Box::new(Expression::Null(Type::Mixed))),
            Some(Type::Mixed) => call,
            Some(kind) => Expression::Boxed(kind, Box::new(call)),
        })
    });
    direct.unwrap_or_else(|| {
        let held = passed.remove(0);
        let mut values = vec![Expression::Boxed(Type::Object, Box::new(held))];
        values.extend(passed);

        Expression::Named(Box::new(name), values)
    })
}

/// The program with the classes and functions of the packages after its own.
///
/// The first of those functions is numbered where the program's end, and each class table is as wide as the slots of
/// both. A call the program writes to a function of the packages by its name is a call of that function. Each class
/// of the program that extends a class of the packages takes its fields, its methods and its properties, and what it
/// declares again runs where the package's code reaches it.
#[must_use]
pub fn join(
    mut program: Program,
    mut classes: Vec<Class>,
    mut functions: Vec<Function>,
    slots: &[(Vec<u8>, Vec<u8>, usize)],
    children: &[PlainChild],
    interfaces: &[PlainInterface],
    made: &[PlainMade],
) -> Program {
    let base = Offsets {
        classes: program.classes.len(),
        functions: program.functions.len(),
        slots: program.classes.iter().map(|class| class.methods.len()).max().unwrap_or(0),
        count: classes.len(),
        links: None,
        caught: None,
    };
    shift(&mut classes, &mut functions, base);
    // The package's code writes fields of the program's objects by rules of its own.
    program.acyclic = false;
    for class in &mut program.classes {
        class.cyclic |= class.fields.iter().copied().any(Type::may_hold_objects);
    }
    let signed: std::collections::BTreeMap<usize, &Vec<Taken>> =
        classes.iter().flat_map(|class| class.signatures.iter().map(|(function, taken)| (function.0, taken))).collect();
    let links: Vec<Linked> = functions
        .iter()
        .enumerate()
        .map(|(at, function)| Linked {
            name: function.name.to_ascii_lowercase(),
            id: FunctionId(base.functions + at),
            parameters: function.locals[..function.parameters].to_vec(),
            returns: function.returns,
            defaults: signed
                .get(&(base.functions + at))
                .map_or_else(Vec::new, |taken| taken.iter().map(|taken| taken.default.clone()).collect()),
            direct: signed.get(&(base.functions + at)).is_some_and(|taken| {
                function.parameters == taken.len() + 1
                    && taken.iter().all(|taken| taken.mask != Some(0) && !taken.name.starts_with(b"..."))
            }),
        })
        .collect();
    let below = declared_again(&links, &classes);
    let mut links = with_inherited(links, &classes);
    settle(&mut links, &below, children);
    let links = with_children(links, children);
    let caught = Some((base.classes, classes.as_slice()));
    let linking = Offsets { classes: 0, functions: 0, slots: 0, count: 0, links: Some(&links), caught };
    for function in &mut program.functions {
        statements(&mut function.body, linking);
    }
    program.classes.extend(classes);
    program.functions.extend(functions);
    for child in children {
        extend(&mut program, base, slots, child);
    }
    implement(&mut program, base, interfaces);
    for held in made {
        make(&mut program, held);
    }
    let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or(0);
    for class in &mut program.classes {
        class.methods.resize(width, None);
    }

    program
}

/// What makes an object of the class of the program, where plain PHP makes one by the class's name: a function that runs
/// its constructor, as the wrapper of a class of the packages does.
fn make(program: &mut Program, held: &PlainMade) {
    let (parameters, locals, body) = match &held.construct {
        Some((construct, _)) => {
            let taken = &program.functions[construct.0];
            let parameters = taken.parameters;
            let locals = taken.locals[..parameters].to_vec();
            let call = Expression::Call(*construct, (0..parameters).map(|at| Expression::Local(Local(at))).collect());

            (parameters, locals, vec![Statement::Evaluate(call)])
        }
        None => (1, vec![Type::Object], Vec::new()),
    };
    let name = [program.classes[held.class.0].name.clone(), b"::new object".to_vec()].concat();
    if program.functions.iter().any(|function| function.name == name) {
        return;
    }
    let made = FunctionId(program.functions.len());
    if let Some((_, signature)) = &held.construct {
        program.classes[held.class.0].signatures.push((made, signature.clone()));
    }
    for (function, taken) in &held.methods {
        program.classes[held.class.0].signatures.push((*function, taken.clone()));
    }
    program.functions.push(Function {
        name,
        parameters,
        locals,
        returns: None,
        asynchronous: false,
        yields: None,
        body,
    });
}

/// Each class of the packages that implements an interface of the program runs the method of the same name for the
/// interface's slot of it, as the program's own classes do.
fn implement(program: &mut Program, base: Offsets<'_>, interfaces: &[PlainInterface]) {
    let package = base.classes..program.classes.len();
    let functions: HashMap<Vec<u8>, FunctionId> = program.functions[base.functions..]
        .iter()
        .enumerate()
        .map(|(at, function)| (function.name.to_ascii_lowercase(), FunctionId(base.functions + at)))
        .collect();
    let mut added = Vec::new();
    for at in package {
        let class = &program.classes[at];
        if class.interface || class.name.ends_with(b"::") {
            continue;
        }
        let own = [class.spelled().to_ascii_lowercase(), b"::".to_vec()].concat();
        let mut filled = Vec::new();
        for interface in interfaces {
            if !class.above.iter().any(|held| held.eq_ignore_ascii_case(&interface.name)) {
                continue;
            }
            for member in &interface.methods {
                let name = &member.name;
                let named =
                    |class: &[u8]| functions.get(&[class.to_ascii_lowercase(), b"::".to_vec(), name.clone()].concat());
                let found = functions
                    .get(&[own.clone(), name.clone()].concat())
                    .or_else(|| class.above.iter().find_map(|above| named(above)))
                    .copied();
                let target =
                    found.filter(|target| program.functions[target.0].parameters == member.parameters.len() + 1);
                // A property the interface states as `{ get; }` is what the class holds under the name.
                let held = class.properties.iter().find(|held| held.name.eq_ignore_ascii_case(name));
                let bridge = match (target, held) {
                    (Some(target), _) => slotted(&program.functions[target.0], target, member),
                    (None, Some(held)) if member.parameters.is_empty() => property_slotted(&held.name, member),
                    _ => continue,
                };
                let number = program.functions.len() + added.len();
                added.push(bridge);
                filled.push((member.column, FunctionId(number)));
            }
        }
        let class = &mut program.classes[at];
        for (column, function) in filled {
            if class.methods.len() <= column {
                class.methods.resize(column + 1, None);
            }
            class.methods[column] = Some(function);
        }
    }
    program.functions.extend(added);
}

const BOOL: u64 = 2;
const INT: u64 = 4;
const FLOAT: u64 = 8;
const STRING: u64 = 16;
const STRICT: u64 = 128;

/// The mask of the declared type that `sharp_mixed_check` reads for a scalar type.
fn member_mask(kind: Type) -> Option<u64> {
    match kind {
        Type::Bool => Some(BOOL),
        Type::Int => Some(INT),
        Type::Float => Some(FLOAT),
        Type::Text => Some(STRING),
        _ => None,
    }
}

/// The function that takes what the interface's slot takes and runs the method. The method takes and gives a value of
/// any type for each, or the type its own declaration names, which it then already checked.
fn slotted(target: &Function, id: FunctionId, member: &PlainMember) -> Function {
    let returns = member.returns;
    let mut locals = vec![Type::Object];
    locals.extend(&member.parameters);
    let arguments = locals.iter().enumerate().map(|(at, kind)| {
        let held = Expression::Local(Local(at));
        match target.locals.get(at) {
            Some(taken) if at == 0 || taken == kind => held,
            _ if *kind == Type::Mixed => held,
            _ => Expression::Boxed(*kind, Box::new(held)),
        }
    });
    let call = Expression::Call(id, arguments.collect());
    let body = match returns {
        None => vec![Statement::Evaluate(call)],
        Some(kind) if target.returns == Some(kind) => vec![Statement::Return(Some(call))],
        Some(Type::Mixed) => vec![Statement::Return(Some(call))],
        Some(Type::Object) => vec![Statement::Return(Some(Expression::Unboxed(Type::Object, Box::new(call))))],
        Some(kind) => {
            let checked = match (&member.told, member_mask(kind)) {
                (Some(told), Some(mask)) => {
                    Expression::Checked(mask | STRICT, Box::new(call), told.clone(), Vec::new())
                }
                _ => call,
            };

            vec![Statement::Return(Some(Expression::Cast(kind, Box::new(checked))))]
        }
    };

    Function {
        name: b"bridge".to_vec(),
        parameters: locals.len(),
        locals,
        returns,
        asynchronous: false,
        yields: None,
        body,
    }
}

/// The function that takes the object and gives what its property of the name holds, for the slot of the interface's
/// property.
fn property_slotted(property: &[u8], member: &PlainMember) -> Function {
    let passed = vec![
        Expression::Boxed(Type::Object, Box::new(Expression::Local(Local(0)))),
        Expression::Text(property.to_vec()),
        Expression::Text(Vec::new()),
        Expression::Boxed(Type::Int, Box::new(Expression::Int(0))),
    ];
    let read = Expression::Runtime("sharp_property", Type::Mixed, passed);
    let body = match member.returns {
        None => vec![Statement::Evaluate(read)],
        Some(Type::Mixed) => vec![Statement::Return(Some(read))],
        Some(Type::Object) => vec![Statement::Return(Some(Expression::Unboxed(Type::Object, Box::new(read))))],
        Some(kind) => vec![Statement::Return(Some(Expression::Cast(kind, Box::new(read))))],
    };

    Function {
        name: b"bridge".to_vec(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: member.returns,
        asynchronous: false,
        yields: None,
        body,
    }
}

/// The class and the method of a function name `class::method`.
fn split_name(name: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = name.windows(2).position(|pair| pair == b"::")?;

    Some((&name[..at], &name[at + 2..]))
}

/// The method name of a function name `class::method`, with no overload mark.
fn bare(method: &[u8]) -> &[u8] {
    method.split(|byte| *byte == 0).next().unwrap_or(method)
}

/// Each pair of a class and a method that a class extending it declares again, by lowercase names.
fn declared_again(links: &[Linked], classes: &[Class]) -> HashSet<(Vec<u8>, Vec<u8>)> {
    let mut declared: HashMap<&[u8], Vec<&[u8]>> = HashMap::default();
    for held in links {
        if let Some((class, method)) = split_name(&held.name) {
            declared.entry(class).or_default().push(bare(method));
        }
    }
    let mut again = HashSet::default();
    for class in classes.iter().filter(|class| !class.name.ends_with(b"::")) {
        let Some(methods) = declared.get(class.spelled().to_ascii_lowercase().as_slice()) else {
            continue;
        };
        for above in &class.above {
            for method in methods {
                again.insert((above.to_ascii_lowercase(), method.to_vec()));
            }
        }
    }

    again
}

/// Each method a class of the packages takes from the one it extends, as its own, so a call that names the class
/// finds it.
fn with_inherited(mut links: Vec<Linked>, classes: &[Class]) -> Vec<Linked> {
    let places: HashMap<usize, usize> = links.iter().enumerate().map(|(at, held)| (held.id.0, at)).collect();
    let mut names: HashSet<Vec<u8>> = links.iter().map(|held| held.name.clone()).collect();
    let mut added = Vec::new();
    for class in classes.iter().filter(|class| !class.name.ends_with(b"::")) {
        let own = [class.spelled().to_ascii_lowercase(), b"::".to_vec()].concat();
        for (method, function) in &class.inherited {
            let name = [own.clone(), method.to_ascii_lowercase()].concat();
            if let Some(at) = places.get(&function.0)
                && names.insert(name.clone())
            {
                added.push(Linked { name, ..links[*at].clone() });
            }
        }
    }
    links.extend(added);

    links
}

/// Takes the direct call from each function a class below its own declares again, and from each method that a class
/// of the program declares again, which an object of that class runs instead.
fn settle(links: &mut [Linked], below: &HashSet<(Vec<u8>, Vec<u8>)>, children: &[PlainChild]) {
    let of_program: HashSet<&[u8]> =
        children.iter().flat_map(|child| child.methods.iter().map(|(name, _)| bare(name))).collect();
    for held in links {
        let Some((class, method)) = split_name(&held.name) else {
            continue;
        };
        let method = bare(method);
        if of_program.contains(method) || below.contains(&(class.to_vec(), method.to_vec())) {
            held.direct = false;
        }
    }
}

/// Each method of a class of the packages that a child's stub has no copy of, as the child's own, so a call that
/// names the child finds the one the class it extends has.
fn with_children(mut links: Vec<Linked>, children: &[PlainChild]) -> Vec<Linked> {
    for child in children {
        let own = [child.name.clone(), b"::".to_vec()].concat();
        let above = [child.parent.to_ascii_lowercase(), b"::".to_vec()].concat();
        let mut added = Vec::new();
        for held in &links {
            let Some(method) = held.name.strip_prefix(above.as_slice()) else {
                continue;
            };
            let name = [own.clone(), method.to_vec()].concat();
            let bare = method.split(|byte| *byte == 0).next().unwrap_or(method);
            let wanted = [own.clone(), bare.to_vec()].concat();
            let found = links
                .iter()
                .any(|other| other.name == wanted || other.name.starts_with(&[wanted.clone(), vec![0]].concat()));
            if !found {
                added.push(Linked { name, ..held.clone() });
            }
        }
        links.extend(added);
    }

    links
}

/// The class of the child takes what the class of the packages it extends has, and runs what it declares again.
fn extend(program: &mut Program, base: Offsets<'_>, slots: &[(Vec<u8>, Vec<u8>, usize)], child: &PlainChild) {
    let package = base.classes..program.classes.len();
    let Some(above) =
        program.classes[package.clone()].iter().find(|class| class.name.eq_ignore_ascii_case(&child.parent))
    else {
        return;
    };
    let above = above.clone();
    let stub = program.classes[package.clone()].iter().position(|class| class.name.eq_ignore_ascii_case(&child.name));
    // The stub's own statics hold nothing, and neither it nor the stub may take the name the program's class has.
    let statics = [child.name.clone(), b"::".to_vec()].concat();
    for class in &mut program.classes[package] {
        if class.name.eq_ignore_ascii_case(&statics) {
            class.name = [child.name.clone(), b" stub::".to_vec()].concat();
        }
    }
    // What the stub holds is what the class above holds, written for the child.
    let stub = stub.map(|at| {
        let held = &mut program.classes[base.classes + at];
        held.name.extend_from_slice(b" stub");

        held.clone()
    });
    let prefix = [above.spelled().to_ascii_lowercase(), b"::".to_vec()].concat();
    let mut inherited = stub.as_ref().map_or_else(|| above.inherited.clone(), |stub| stub.inherited.clone());
    for (at, function) in program.functions[base.functions..].iter().enumerate() {
        let lower = function.name.to_ascii_lowercase();
        if let Some(method) = lower.strip_prefix(prefix.as_slice())
            && method != b"new object"
            && !inherited.iter().any(|(held, _)| held.eq_ignore_ascii_case(&function.name[prefix.len()..]))
        {
            inherited.push((function.name[prefix.len()..].to_vec(), FunctionId(base.functions + at)));
        }
    }
    let functions = program.functions.len();
    let mut added = Vec::new();
    let class = &mut program.classes[child.class.0];
    for (at, held) in above.properties.iter().enumerate().take(above.fields.len()) {
        if let Some(own) = class.properties.get_mut(at) {
            *own = held.clone();
        }
    }
    for (at, get, put) in &child.properties {
        if let Some(own) = class.properties.get_mut(*at) {
            own.word = Some(*get);
            own.set = Some(*put);
            own.declared_by.clone_from(&above.name);
        }
    }
    class.restricted.clone_from(&above.restricted);
    let own = std::mem::take(&mut class.signatures);
    class.signatures.clone_from(&above.signatures);
    class.signatures.extend(own);
    class.numbered = above.numbered;
    class.parent.clone_from(&above.name);
    class.above = [vec![above.name.clone()], above.above.clone()].concat();
    class.inherited = inherited;
    let table = stub.as_ref().map_or(&above.methods, |stub| &stub.methods);
    if class.methods.len() < table.len() {
        class.methods.resize(table.len(), None);
    }
    for (place, method) in table.iter().enumerate() {
        if class.methods[place].is_none() {
            class.methods[place] = *method;
        }
    }
    let reaches = |declaring: &[u8]| {
        declaring.eq_ignore_ascii_case(&above.name)
            || above.above.iter().any(|held| held.eq_ignore_ascii_case(declaring))
    };
    for (name, bridge) in &child.methods {
        for (declaring, method, place) in slots {
            if method != name || !reaches(declaring) {
                continue;
            }
            let column = base.slots + place;
            let slot = program_slot(&program.classes, base, column);
            let function = match slot.and_then(|function| program.functions.get(function.0)) {
                Some(taken) => adapted(taken, *bridge, functions + added.len(), &mut added),
                None => *bridge,
            };
            let class = &mut program.classes[child.class.0];
            if class.methods.len() <= column {
                class.methods.resize(column + 1, None);
            }
            class.methods[column] = Some(function);
        }
    }
    program.functions.extend(added);
    // What was written for the stub is the program's class's own, by the name the program runs it under.
    let own = [child.name.clone(), b"::".to_vec()].concat();
    let runs = program.classes[child.class.0].name.clone();
    for function in &mut program.functions[base.functions..] {
        if function.name.len() > own.len() && function.name[..own.len()].eq_ignore_ascii_case(&own) {
            let made = [b"new object".as_slice(), b"bare object", b"copy"]
                .iter()
                .any(|method| function.name[own.len()..].eq_ignore_ascii_case(method));
            function.name = if made {
                [runs.clone(), b" stub ".to_vec(), function.name[own.len()..].to_vec()].concat()
            } else {
                [runs.clone(), function.name[own.len() - 2..].to_vec()].concat()
            };
        }
    }
    // A `new` of the class by its name runs the program's constructor, which runs the one of the plain class.
    if let Some((construct, signature)) = &child.construct {
        let taken = &program.functions[construct.0];
        let parameters = taken.parameters;
        let locals = taken.locals[..parameters].to_vec();
        let call = Expression::Call(*construct, (0..parameters).map(|at| Expression::Local(Local(at))).collect());
        let made = FunctionId(program.functions.len());
        program.classes[child.class.0].signatures.push((made, signature.clone()));
        program.functions.push(Function {
            name: [runs, b"::new object".to_vec()].concat(),
            parameters,
            locals,
            returns: None,
            asynchronous: false,
            yields: None,
            body: vec![Statement::Evaluate(call)],
        });
    }
}

/// The function a class of the packages runs for the slot, which says what the slot takes and gives.
fn program_slot(classes: &[Class], base: Offsets<'_>, column: usize) -> Option<FunctionId> {
    classes[base.classes..].iter().find_map(|class| class.methods.get(column).copied().flatten())
}

/// The function of the bridge as the slot's function takes and gives, which is the bridge itself where they agree.
fn adapted(slot: &Function, bridge: FunctionId, number: usize, added: &mut Vec<Function>) -> FunctionId {
    let taken = &slot.locals[..slot.parameters];
    if taken.iter().skip(1).all(|kind| *kind == Type::Mixed) && slot.returns == Some(Type::Mixed) {
        return bridge;
    }
    let arguments = taken.iter().enumerate().map(|(at, kind)| {
        let held = Expression::Local(Local(at));
        if at == 0 || *kind == Type::Mixed { held } else { Expression::Boxed(*kind, Box::new(held)) }
    });
    let call = Expression::Call(bridge, arguments.collect());
    let body = match slot.returns {
        None => vec![Statement::Evaluate(call)],
        Some(Type::Mixed) => vec![Statement::Return(Some(call))],
        Some(Type::Object) => vec![Statement::Return(Some(Expression::Unboxed(Type::Object, Box::new(call))))],
        Some(kind) => vec![Statement::Return(Some(Expression::Cast(kind, Box::new(call))))],
    };
    added.push(Function {
        name: b"bridge".to_vec(),
        parameters: slot.parameters,
        locals: taken.to_vec(),
        returns: slot.returns,
        asynchronous: false,
        yields: None,
        body,
    });

    FunctionId(number)
}
