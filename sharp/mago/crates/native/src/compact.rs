//! Holds the number of a `Decimal` or a `BigInteger` in two words, where only the program's own code reads it.
//!
//! [`crate::numbers`] has the two classes keep what an operator gave, which is an object of the runtime for each number.
//! A price has few digits, so its digits and where their point stands fit in one word. The other word is the object of a
//! number that has more, and null for any other, as OCaml's Zarith holds an integer. So a sum of two prices is one
//! addition, and a list of them lies in one piece.
//!
//! It changes every place that holds such a number, or none: where some code would take it for a `string`, the program
//! stays as it is.

use mago_hash::HashSet;

use crate::kinds::Kinds;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Flat;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Json;
use crate::mir::JsonRead;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::narrow::retype;
use crate::numbers::TEXT;
use crate::numbers::is_number_class;
use crate::numbers::reads_number;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// The class whose fields the two words are.
pub(crate) const NUMBER: &[u8] = b"BcMath.Number";

/// The first of the two words where there is no number, as the runtime's `compact.rs` writes it.
pub(crate) const NONE: i64 = i64::MIN;

/// What the runtime's functions on a number in two words are called from.
pub(crate) const COMPACT: &str = "sharp_number_compact_";

/// Each function of the runtime on numbers and the one that takes them in two words, with how many of them it takes, all
/// before its other arguments, and whether it gives one.
const FUNCTIONS: [(&str, &str, usize, bool); 13] = [
    ("sharp_number_new", "sharp_number_compact_new", 0, true),
    ("sharp_number_of", "sharp_number_compact_of", 0, true),
    ("sharp_number_of_int", "sharp_number_compact_of_int", 0, true),
    ("sharp_number_written", "sharp_number_compact_written", 1, false),
    ("sharp_number_scale", "sharp_number_compact_scale", 1, false),
    ("sharp_number_add", "sharp_number_compact_add", 2, true),
    ("sharp_number_sub", "sharp_number_compact_sub", 2, true),
    ("sharp_number_mul", "sharp_number_compact_mul", 2, true),
    ("sharp_number_div", "sharp_number_compact_div", 2, true),
    ("sharp_number_mod", "sharp_number_compact_mod", 2, true),
    ("sharp_number_pow", "sharp_number_compact_pow", 1, true),
    ("sharp_number_round", "sharp_number_compact_round", 1, true),
    ("sharp_number_compare", "sharp_number_compact_compare", 2, false),
];

fn compact(symbol: &str) -> Option<(&'static str, usize, bool)> {
    FUNCTIONS
        .iter()
        .find(|(of_texts, ..)| *of_texts == symbol)
        .map(|(_, compact, takes, gives)| (*compact, *takes, *gives))
}

/// Has every number of the program be two words, where each place that holds one is known.
pub(crate) fn hold(program: &mut Program) {
    let classes: Vec<usize> =
        (0..program.classes.len()).filter(|&class| is_number_class(&program.classes[class].name)).collect();
    let is_own = |class: &Class| {
        matches!(class.json, None | Some(Json::Value(_)))
            && class.properties.iter().all(|property| property.word.is_none() && property.set.is_none())
    };
    if classes.is_empty() || !classes.iter().all(|&class| is_own(&program.classes[class])) {
        return;
    }
    let number = Flat { class: program.classes.len(), fields: &[Type::Int, Type::Text], nullable: false };
    let mut finder = Finder {
        readers: program.functions.iter().map(reads_number).collect(),
        locals: vec![HashSet::default(); program.functions.len()],
        returns: vec![false; program.functions.len()],
        kinds: Kinds::of(&program.classes, &program.functions),
        classes,
        kind: Type::Struct(number),
        at: 0,
        is_whole: true,
    };
    while finder.find(&program.functions) {}
    let takes = |function: usize| {
        finder.returns[function]
            || finder.locals[function].iter().any(|local| *local < program.functions[function].parameters)
    };
    let in_a_slot = program.classes.iter().flat_map(|class| class.methods.iter().flatten());
    if in_a_slot.into_iter().any(|method| takes(method.0)) {
        return;
    }
    let mut functions = program.functions.clone();
    for (index, function) in functions.iter_mut().enumerate() {
        finder.at = index;
        finder.statements(&mut function.body);
        for local in &finder.locals[index] {
            function.locals[*local] = finder.kind;
        }
        if finder.returns[index] {
            function.returns = Some(finder.kind);
        }
    }
    if !finder.is_whole {
        return;
    }
    let one = &program.classes[finder.classes[0]];
    let class = Class {
        name: NUMBER.to_vec(),
        fields: number.fields.to_vec(),
        methods: vec![None; one.methods.len()],
        properties: Vec::new(),
        inherited: Vec::new(),
        parent: Vec::new(),
        above: Vec::new(),
        restricted: Vec::new(),
        signatures: Vec::new(),
        uses: Vec::new(),
        described: Vec::new(),
        ..one.clone()
    };
    for &class in &finder.classes {
        let held = &mut program.classes[class];
        held.fields[TEXT] = finder.kind;
        if let Some(Json::Value(JsonRead::Slot(..))) = held.json {
            held.json = Some(Json::Value(JsonRead::Call(FunctionId(functions.len()))));
            functions.push(written(&held.name, class));
        }
    }
    program.classes.push(class);
    retype(&mut program.classes, &mut functions);
    program.functions = functions;
}

/// The function that gives JSON the digits of an object of the class.
fn written(name: &[u8], class: usize) -> Function {
    let number = Expression::Field(Box::new(Expression::Local(Local(0))), ClassId(class), TEXT);
    let digits = Expression::Runtime("sharp_number_compact_written", Type::Text, vec![number]);

    Function {
        name: [name, b"::written"].concat(),
        parameters: 1,
        locals: vec![Type::Object],
        returns: Some(Type::Mixed),
        asynchronous: false,
        yields: None,
        body: vec![Statement::Return(Some(Expression::Boxed(Type::Text, Box::new(digits))))],
    }
}

struct Finder {
    /// The two classes, where the program has them.
    classes: Vec<usize>,
    /// Whether each function reads a text as a number.
    readers: Vec<bool>,
    /// The locals of each function that hold a number, and whether it gives one.
    locals: Vec<HashSet<usize>>,
    returns: Vec<bool>,
    kinds: Kinds,
    /// The type of a number in two words.
    kind: Type,
    at: usize,
    /// Whether every number so far went to a place that holds one.
    is_whole: bool,
}

impl Finder {
    fn is_of_number(&self, class: usize, field: usize) -> bool {
        field == TEXT && self.classes.contains(&class)
    }

    /// Whether the expression gives a number that is no `string`.
    fn is_number(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) => {
                self.locals[self.at].contains(&local.0)
            }
            Expression::At(_, value) | Expression::Then(_, value) | Expression::Around(_, value, _) => {
                self.is_number(value)
            }
            Expression::Conditional(_, then, otherwise) => self.is_number(then) || self.is_number(otherwise),
            Expression::Runtime(symbol, ..) => compact(symbol).is_some_and(|(_, _, gives)| gives),
            Expression::Call(function, arguments) => {
                self.returns[function.0]
                    || self.readers[function.0] && arguments.iter().any(|value| self.is_number(value))
            }
            Expression::Field(_, class, field) => self.is_of_number(class.0, *field),
            Expression::Part(value, field) => match self.kinds.kind(self.at, value) {
                Some(Type::Struct(flat)) => self.is_of_number(flat.class, *field),
                _ => false,
            },
            _ => false,
        }
    }

    /// Finds more of the places that a number goes to, and says whether there were any.
    fn find(&mut self, functions: &[Function]) -> bool {
        let mut found = Vec::new();
        let mut returns = Vec::new();
        for (index, function) in functions.iter().enumerate() {
            self.at = index;
            each_in(&function.body, &mut |node| match node {
                Node::Statement(Statement::Set(local, value)) if self.is_number(value) => {
                    found.push((index, local.0));
                }
                Node::Expression(Expression::Assign(local, value) | Expression::Replace(local, value))
                    if self.is_number(value) =>
                {
                    found.push((index, local.0));
                }
                Node::Statement(Statement::Return(Some(value))) if self.is_number(value) => returns.push(index),
                Node::Expression(Expression::Call(called, arguments)) if !self.readers[called.0] => {
                    let given = arguments.iter().enumerate().filter(|(_, value)| self.is_number(value));
                    found.extend(given.map(|(at, _)| (called.0, at)));
                }
                Node::Expression(Expression::New(_, called, arguments) | Expression::Value(_, called, arguments)) => {
                    let given = arguments.iter().enumerate().filter(|(_, value)| self.is_number(value));
                    found.extend(given.map(|(at, _)| (called.0, at + 1)));
                }
                _ => {}
            });
        }
        let mut more = false;
        for (function, local) in found {
            more |= self.locals[function].insert(local);
        }
        for function in returns {
            more |= !std::mem::replace(&mut self.returns[function], true);
        }

        more
    }

    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &mut Statement) {
        match statement {
            Statement::Set(local, value) => self.given(self.locals[self.at].contains(&local.0), value),
            Statement::Return(Some(value)) => self.given(self.returns[self.at], value),
            Statement::Evaluate(value) => self.given(self.is_number(value), value),
            _ => parts(statement, &mut |child| self.child(child)),
        }
    }

    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => self.given(false, expression),
            Child::Place(place) => {
                if let Place::Field(_, class, field) = &*place {
                    self.is_whole &= !self.is_of_number(class.0, *field);
                }
                if let Place::Local(local) = &*place {
                    self.is_whole &= !self.locals[self.at].contains(&local.0);
                }
                each_child(Child::Place(place), &mut |held| self.given(false, held));
            }
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => self.statements(statements),
        }
    }

    /// The expression goes to a place that holds a number, or to any other.
    fn given(&mut self, is_number: bool, expression: &mut Expression) {
        if is_number {
            self.number(expression);
        } else {
            self.is_whole &= !self.is_number(expression);
            self.expression(expression);
        }
    }

    fn arguments(&mut self, function: usize, first: usize, arguments: &mut [Expression]) {
        for (index, argument) in arguments.iter_mut().enumerate() {
            self.given(self.locals[function].contains(&(first + index)), argument);
        }
    }

    /// Has the expression give a number in two words.
    fn number(&mut self, expression: &mut Expression) {
        match expression {
            Expression::Local(local) => self.is_whole &= self.locals[self.at].contains(&local.0),
            Expression::At(_, value) => self.number(value),
            Expression::Then(first, value) => {
                self.given(self.is_number(first), first);
                self.number(value);
            }
            Expression::Around(before, value, after) => {
                self.statements(before);
                self.number(value);
                self.statements(after);
            }
            Expression::Conditional(condition, then, otherwise) => {
                self.given(false, condition);
                self.number(then);
                self.number(otherwise);
            }
            Expression::Throw(exception, kind) => {
                self.given(false, exception);
                *kind = self.kind;
            }
            Expression::Leave(statement, kind) => {
                self.statement(statement);
                *kind = self.kind;
            }
            // A number that is read as one again is itself.
            Expression::Call(called, arguments)
                if self.readers[called.0] && matches!(arguments.as_slice(), [value] if self.is_number(value)) =>
            {
                if let Some(value) = arguments.pop() {
                    *expression = value;
                }
                self.number(expression);
            }
            Expression::Part(value, _) if self.is_number(expression) => {
                let Expression::Part(value, _) = expression else {
                    return;
                };
                self.expression(value);
            }
            _ => {
                self.is_whole &= self.is_number(expression);
                self.expression(expression);
            }
        }
    }

    /// Walks an expression whose value goes to the place it stands in as it is.
    fn expression(&mut self, expression: &mut Expression) {
        match expression {
            Expression::Assign(local, value) | Expression::Replace(local, value) => {
                self.given(self.locals[self.at].contains(&local.0), value);
            }
            Expression::Then(first, value) => {
                self.given(self.is_number(first), first);
                self.given(false, value);
            }
            Expression::IsNull(value) => self.given(self.is_number(value), value),
            Expression::Call(called, arguments) => self.arguments(called.0, 0, arguments),
            Expression::New(_, called, arguments) | Expression::Value(_, called, arguments) => {
                self.arguments(called.0, 1, arguments);
            }
            Expression::SetField(object, class, field, value) => {
                self.given(false, object);
                self.given(self.is_of_number(class.0, *field), value);
            }
            Expression::Initialize(object, class, values) => {
                self.given(false, object);
                for (field, value) in values {
                    self.given(self.is_of_number(class.0, *field), value);
                }
            }
            Expression::Fields(flat, from, values) => {
                if let Some(from) = from {
                    self.given(false, from);
                }
                for (field, value) in values {
                    self.given(self.is_of_number(flat.class, *field), value);
                }
            }
            Expression::Runtime(symbol, kind, arguments) if let Some((held, takes, gives)) = compact(symbol) => {
                for (index, argument) in arguments.iter_mut().enumerate() {
                    self.given(index < takes, argument);
                }
                *symbol = held;
                if gives {
                    *kind = self.kind;
                }
            }
            _ => children(expression, &mut |child| self.child(child)),
        }
    }
}
