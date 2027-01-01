//! Holds one character of a text as a number: its bytes, the first one the lowest.
//!
//! A lexer reads `letters[at]` into a local, compares it with `"("` and asks `isLetter()` of it. Each of those reads a
//! text through a pointer, and counts one holder more and one less. So a local that holds nothing but such a character
//! holds its bytes, which a processor compares in one step, and code that needs a text makes one of them. A function
//! that is given a character, and asks no more of it, has a copy that takes the number.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::points::POINT;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// The runtime's text of a character that a number holds.
pub(crate) const WRITTEN: &str = "sharp_text_of_character";

/// The runtime's number of the character that a loop over a text is at.
pub(crate) const WALKED: &str = "sharp_text_character_of";

/// The most places that make a text of a character again, for a local that holds the number.
const MADE_AGAIN: usize = 1;

struct Characters {
    functions: Vec<Function>,
    /// The copy of each function that takes the parameter as a number, or none where it asks for the text.
    copies: HashMap<(usize, usize), Option<usize>>,
    /// The function and the parameter whose copy is being made, and where that goes.
    making: Option<((usize, usize), usize)>,
}

pub(crate) fn hold(program: &mut Program) {
    let functions = std::mem::take(&mut program.functions);
    let mut characters = Characters { functions, copies: HashMap::default(), making: None };
    let mut function = 0;
    while function < characters.functions.len() {
        if reads_characters(&characters.functions[function]) {
            let changed = characters.changed(characters.functions[function].clone(), None);
            if let Some(changed) = changed {
                characters.functions[function] = changed;
            }
        }
        function += 1;
    }
    program.functions = characters.functions;
}

fn reads_characters(function: &Function) -> bool {
    let mut reads = false;
    each_in(&function.body, &mut |node| {
        reads |= matches!(
            node,
            Node::Expression(Expression::Runtime(
                "sharp_text_letter" | "sharp_text_character_before" | "sharp_text_character_end" | WRITTEN,
                ..
            ))
        );
    });

    reads
}

impl Characters {
    /// The function with each local that can hold a character as a number holding it so, and the parameter too, or none
    /// where the parameter can't.
    fn changed(&mut self, function: Function, parameter: Option<Local>) -> Option<Function> {
        let ends =
            ["sharp_text_character_before", "sharp_text_character_end"].map(|symbol| given_by(symbol, &function));
        let mut held = candidates(&function);
        held.extend(parameter);
        loop {
            let mut copy = function.clone();
            let (made, refused) = (HashMap::default(), HashSet::default());
            let mut writer = Writer { all: self, held: &held, ends: &ends, made, refused };
            for statement in &mut copy.body {
                writer.statement(statement);
            }
            let Writer { made, mut refused, .. } = writer;
            let is_asked_for = |local: &Local| made.get(local).copied().unwrap_or_default() > most(*local, parameter);
            refused.extend(held.iter().copied().filter(is_asked_for));
            if parameter.is_some_and(|parameter| refused.contains(&parameter)) {
                return None;
            }
            if refused.is_empty() {
                for local in &held {
                    copy.locals[local.0] = Type::Int;
                }

                return Some(copy);
            }
            held.retain(|local| !refused.contains(local));
        }
    }

    /// The copy of the function that takes the parameter as a number, where all it does with it can be done with one.
    fn copy(&mut self, function: usize, parameter: usize) -> Option<usize> {
        // One that calls itself with the character calls its copy.
        if let Some((made, copy)) = self.making
            && made == (function, parameter)
        {
            return Some(copy);
        }
        if let Some(copy) = self.copies.get(&(function, parameter)) {
            return *copy;
        }
        // One that is called again through another is no such function while it is looked at.
        self.copies.insert((function, parameter), None);
        let of = &self.functions[function];
        if of.locals.get(parameter) != Some(&Type::Text) || of.asynchronous || of.yields.is_some() {
            return None;
        }
        let of = of.clone();
        let copy = self.functions.len();
        self.functions.push(of.clone());
        let outer = self.making.replace(((function, parameter), copy));
        let changed = self.changed(of, Some(Local(parameter)));
        self.making = outer;
        let Some(changed) = changed else {
            if self.functions.len() == copy + 1 {
                self.functions.pop();
            }
            return None;
        };
        self.functions[copy] = changed;
        self.copies.insert((function, parameter), Some(copy));

        Some(copy)
    }
}

/// How many places may make a text of the character again. A parameter would be made one for each call.
fn most(local: Local, parameter: Option<Local>) -> usize {
    if Some(local) == parameter { 0 } else { MADE_AGAIN }
}

/// The locals that only the runtime's function gives a number.
fn given_by(symbol: &str, function: &Function) -> HashSet<Local> {
    let (mut found, mut others) = (HashSet::default(), Vec::new());
    each_in(&function.body, &mut |node| match node {
        Node::Statement(Statement::Set(local, Expression::Runtime(gives, ..))) if *gives == symbol => {
            _ = found.insert(*local);
        }
        node => changed_by(node, &mut |local| others.push(local)),
    });
    found.retain(|local| !others.contains(local));

    found
}

/// The locals that only statements and plain assignments write.
fn candidates(function: &Function) -> HashSet<Local> {
    let mut writes = vec![0isize; function.locals.len()];
    let mut set = vec![false; function.locals.len()];
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |local| writes[local.0] += 1);
        match node {
            Node::Statement(Statement::Set(local, _)) | Node::Expression(Expression::Assign(local, _)) => {
                writes[local.0] -= 1;
                set[local.0] = true;
            }
            Node::Expression(Expression::Valid(local) | Expression::Current(local, _)) => writes[local.0] += 1,
            _ => {}
        }
    });

    (function.parameters..function.locals.len())
        .filter(|&local| set[local] && writes[local] == 0 && function.locals[local] == Type::Text)
        .map(Local)
        .collect()
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The bytes of a literal of one character as a number, or one that no character has.
fn number_of(literal: &[u8]) -> i64 {
    let mut characters = std::str::from_utf8(literal).unwrap_or_default().chars();
    match (characters.next(), characters.next()) {
        (Some(_), None) => literal.iter().rev().fold(0, |number, byte| (number << 8) | i64::from(*byte)),
        _ => -1,
    }
}

struct Writer<'all> {
    all: &'all mut Characters,
    held: &'all HashSet<Local>,
    /// The locals that hold where a character starts that a loop over a text is at, and those that hold where it ends.
    ends: &'all [HashSet<Local>; 2],
    /// How often a text is made of each local.
    made: HashMap<Local, usize>,
    /// The locals that are given what is no character.
    refused: HashSet<Local>,
}

impl Writer<'_> {
    fn statement(&mut self, statement: &mut Statement) {
        match statement {
            Statement::Set(local, value) if self.held.contains(local) => self.give(*local, value),
            Statement::Evaluate(value) => {
                let mut value = value;
                while let Expression::At(_, inner) = value {
                    value = inner;
                }
                match value {
                    Expression::Assign(local, value) if self.held.contains(local) => self.give(*local, value),
                    value => self.text(value),
                }
            }
            statement => parts(statement, &mut |child| self.child(child)),
        }
    }

    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => statements.iter_mut().for_each(|statement| self.statement(statement)),
            child => each_child(child, &mut |expression| self.text(expression)),
        }
    }

    fn give(&mut self, local: Local, value: &mut Expression) {
        if self.is_character(value) {
            self.number(value);
        } else {
            self.refused.insert(local);
        }
    }

    /// Whether the value is always one character that a number can hold.
    fn is_character(&self, value: &Expression) -> bool {
        match value {
            Expression::Local(local) | Expression::Assign(local, _) => self.held.contains(local),
            Expression::Runtime("sharp_text_letter" | WRITTEN, ..) => true,
            Expression::Runtime("sharp_text_part", _, taken) => {
                let holds = |place: usize| matches!(&taken[place + 1], Expression::Local(end) if self.ends[place].contains(end));

                taken.len() == 3 && (holds(0) || holds(1))
            }
            Expression::At(_, value) | Expression::Then(_, value) => self.is_character(value),
            Expression::Conditional(_, one, other) => {
                let throws = |value: &Expression| matches!(bare(value), Expression::Throw(..));

                self.is_character(one) && (throws(other) || self.is_character(other))
                    || throws(one) && self.is_character(other)
            }
            _ => false,
        }
    }

    /// Has the expression give the number of the character it gives.
    fn number(&mut self, value: &mut Expression) {
        match value {
            Expression::Runtime(WRITTEN, _, taken) => {
                let mut number = taken.pop().unwrap_or(Expression::Int(-1));
                self.text(&mut number);
                *value = number;
            }
            Expression::Runtime(symbol, kind, taken) => {
                let is_walked = *symbol == "sharp_text_part";
                (*symbol, *kind) = (if is_walked { WALKED } else { "sharp_text_character_at" }, Type::Int);
                for taken in taken {
                    self.text(taken);
                }
            }
            Expression::Assign(local, value) => self.give(*local, value),
            Expression::At(_, value) => self.number(value),
            Expression::Then(first, value) => {
                self.text(first);
                self.number(value);
            }
            Expression::Conditional(condition, one, other) => {
                self.text(condition);
                self.number(one);
                self.number(other);
            }
            Expression::Throw(exception, kind) => {
                self.text(exception);
                *kind = Type::Int;
            }
            _ => {}
        }
    }

    /// Changes an expression whose value is used as it was.
    fn text(&mut self, expression: &mut Expression) {
        match expression {
            Expression::Local(local) | Expression::Assign(local, _) if self.held.contains(local) => {
                *self.made.entry(*local).or_default() += 1;
                self.written(expression);
            }
            Expression::Binary(Binary::Equal | Binary::NotEqual, kind @ Type::Text, one, other) => {
                let literal = |value: &Expression| match bare(value) {
                    Expression::Text(text) => Some(Expression::Int(number_of(text))),
                    _ => None,
                };
                let are = [self.is_character(one), self.is_character(other)];
                match (are, literal(one), literal(other)) {
                    ([true, true], ..) => {
                        self.number(one);
                        self.number(other);
                    }
                    ([true, false], _, Some(number)) => {
                        self.number(one);
                        **other = number;
                    }
                    ([false, true], Some(number), _) => {
                        self.number(other);
                        **one = number;
                    }
                    // The text is read first, which nobody can tell where it only stands somewhere.
                    ([true, false], ..) if matches!(bare(other), Expression::Local(_) | Expression::Field(..)) => {
                        return self.asked(expression, "sharp_text_is_character");
                    }
                    ([false, true], ..) => {
                        std::mem::swap(one, other);
                        return self.asked(expression, "sharp_text_is_character");
                    }
                    _ => {
                        self.text(one);
                        self.text(other);
                        return;
                    }
                }
                *kind = Type::Int;
            }
            Expression::Runtime("sharp_str_contains", _, taken) if self.is_character(&taken[1]) => {
                let number = taken.pop().unwrap_or(Expression::Int(-1));
                let text = taken.pop().unwrap_or(Expression::Null(Type::Text));
                *expression = Expression::Binary(Binary::Equal, Type::Text, Box::new(number), Box::new(text));
                self.asked(expression, "sharp_text_has_character");
            }
            // A character has the code point that is asked for.
            Expression::Conditional(asks, ..) if self.point(asks).is_some() => {
                let mut number = self.point(asks).cloned().unwrap_or(Expression::Int(0));
                self.number(&mut number);
                *expression = Expression::Runtime("sharp_text_character_point", Type::Int, vec![number]);
            }
            // Nobody reads what the first gives.
            Expression::Then(first, value) if self.is_character(first) => {
                self.number(first);
                self.text(value);
            }
            Expression::Runtime(symbol @ "sharp_text_kinds", _, taken) if self.is_character(&taken[0]) => {
                *symbol = "sharp_text_character_kinds";
                self.number(&mut taken[0]);
            }
            Expression::Join(joined) => {
                for part in joined {
                    // A part is written from the number, with no text of its own.
                    if self.is_character(part) {
                        self.written(part);
                    } else {
                        self.text(part);
                    }
                }
            }
            Expression::Call(FunctionId(function), arguments) => {
                for (at, argument) in arguments.iter_mut().enumerate() {
                    if self.is_character(argument)
                        && let Some(copy) = self.all.copy(*function, at)
                    {
                        *function = copy;
                        self.number(argument);
                    } else {
                        self.text(argument);
                    }
                }
            }
            expression => children(expression, &mut |child| self.child(child)),
        }
    }

    /// The character whose first code point the condition asks for.
    fn point<'asks>(&self, asks: &'asks Expression) -> Option<&'asks Expression> {
        let Expression::Binary(Binary::GreaterOrEqual, _, point, _) = asks else {
            return None;
        };
        let Expression::Assign(_, point) = &**point else {
            return None;
        };
        match &**point {
            Expression::Runtime(POINT, _, taken) if taken[1] == Expression::Int(0) && self.is_character(&taken[0]) => {
                taken.first()
            }
            _ => None,
        }
    }

    /// Has the runtime's function say of a text and a character what the comparison of the character with the text does.
    fn asked(&mut self, compared: &mut Expression, symbol: &'static str) {
        let Expression::Binary(operator, _, character, text) = compared else {
            return;
        };
        self.number(character);
        self.text(text);
        let is_equal = *operator == Binary::Equal;
        let taken = [text, character].map(|value| std::mem::replace(&mut **value, Expression::Int(0)));
        let asked = Expression::Runtime(symbol, Type::Bool, taken.into());
        *compared = if is_equal { asked } else { Expression::Unary(Unary::Not, Box::new(asked)) };
    }

    /// Makes a text of the character that the expression gives.
    fn written(&mut self, expression: &mut Expression) {
        self.number(expression);
        let number = std::mem::replace(expression, Expression::Int(0));
        *expression = Expression::Runtime(WRITTEN, Type::Text, vec![number]);
    }
}
