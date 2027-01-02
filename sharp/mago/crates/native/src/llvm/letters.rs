//! Holds the character a loop over a text's characters reads as one number, where the loop mostly asks what it is or
//! adds it to a text. It takes no memory and has no holders, as Rust's `char`.
//!
//! The number is the character's bytes, the first of them lowest, and how many they are from bit 32 on, so it says
//! each character that a text can hold, one that is not UTF-8 too.

use mago_hash::HashMap;

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::basic_block::BasicBlock;
use inkwell::types::BasicType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_written;
use super::borrow::is_quiet;
use super::borrow::without_site;
use super::layouts;
use super::lettered;
use super::loops::Turns;
use super::parts;
use super::signs;
use super::value_type;
use super::written;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

const NEXT_TEXT: &str = "sharp_text_next_character";
pub(super) const NEXT: &str = "sharp_letter_next";
pub(super) const NEXT_POINT: &str = "sharp_text_next_point";
const NEXT_BYTE: &str = "sharp_text_next_byte";
pub(super) const POINT: &str = "sharp_letter_point";
pub(super) const TEXT: &str = "sharp_letter_text";
/// The number that a character has in the order of the characters' bytes.
pub(super) const ORDER: &str = "sharp_letter_order";
const APPEND: &str = "sharp_letter_append";
const REPEAT: &str = "sharp_letter_repeat";
const APPEND_TIMES: &str = "sharp_letter_append_times";
const APPEND_CUT: &str = "sharp_text_append_cut";
const WRITE_CUT: &str = "sharp_text_write_cut";
const APPEND_NUMBER: &str = "sharp_text_append_int";
const WRITE_NUMBER: &str = "sharp_text_write_int";
const CUT: &str = "sharp_text_cut";
const PADDED_CUT: &str = "sharp_text_int_padded_cut";
/// How many bytes a character is written with at most.
const WORD: u64 = 8;
/// How many words sharp/runtime's `CutRoom` has.
const CUT_WORDS: u32 = 5;
/// The byte of a text of one byte below 128, and below 0 for any other text.
pub(super) const BYTE: &str = "sharp_letter_byte";
/// The first code point of a text, or below 0 where it has none.
pub(super) const FIRST_POINT: &str = "sharp_text_first_point";
/// The functions that look for a text in another one, and what looks for a character that is one number.
const SEEKS: [(&str, &str); 2] =
    [("sharp_mb_strpos", "sharp_letter_place"), ("sharp_str_contains", "sharp_letter_is_in")];
/// The number of the character at a place of a text, or below 0 where it has none.
pub(super) const AT: &str = "sharp_letter_at";
/// The number of the character that a text is.
const OF_TEXT: &str = "sharp_letter_of";

/// The number of the character that a text is which stays as it is, or of none for any other text and null.
pub(super) const OF_SHORT: &str = "sharp_letter_of_short";
/// The most bytes of such a text.
const SHORT: u64 = 4;

/// Where the number says how many bytes the character takes.
const LENGTH: u64 = 32;

/// The number of a character of one byte, beside that byte.
pub(super) const ONE: i64 = 1 << LENGTH;

/// The bit that tells an ASCII letter from the same one in the other case.
const CASE: i64 = 0x20;

/// Where a part starts and stops, where the source writes both and the part is some of the first word.
fn near_start(start: &Expression, end: &Expression) -> Option<(u64, u64)> {
    let (Expression::Int(start), Expression::Some(end)) = (without_site(start), without_site(end)) else {
        return None;
    };
    let Expression::Int(end) = without_site(end) else {
        return None;
    };
    let (start, end) = (u64::try_from(*start).ok()?, u64::try_from(*end).ok()?);

    (start < end && end <= WORD).then_some((start, end))
}

/// The number of the character the text is, or none for a text of more than one.
fn number(text: &[u8]) -> Option<i64> {
    let mut characters = std::str::from_utf8(text).ok()?.chars();
    if characters.next().is_some() && characters.next().is_some() {
        return None;
    }
    let bytes = text.iter().rev().fold(0, |bytes, &byte| (bytes << 8) | i64::from(byte));

    Some(bytes | (i64::try_from(text.len()).ok()? << LENGTH))
}

pub(super) fn with_letters(mut program: Program) -> Program {
    let known = Known::of(&program);
    lettered::with_lettered(&mut program, &known);
    let takes = Takes::of(&mut program, &known);
    let sources = program.functions.iter().enumerate().filter(|(id, _)| takes.0[*id].contains(&true));
    let sources = sources.map(|(id, function)| (id, function.clone())).collect();
    for function in &mut program.functions {
        read_characters(function, &known, &takes);
    }
    signs::with_signs(&mut program.functions, &sources, &known, &takes);

    program
}

fn read_characters(function: &mut Function, known: &Known, takes: &Takes) {
    let mut locals = std::mem::take(&mut function.locals);
    walk::statements(&mut function.body, &mut Characters { known, locals: &mut locals });
    function.locals = locals;
    hold(function, known, takes);
    let mut locals = std::mem::take(&mut function.locals);
    walk::statements(&mut function.body, &mut Classes { known, locals: &mut locals });
    function.locals = locals;
}

/// Has the function read each of these parameters, which hold characters, as numbers.
pub(super) fn read_numbers(function: &mut Function, parameters: &[usize], known: &Known, takes: &Takes) {
    let letters = parameters.iter().map(|parameter| (Local(*parameter), Uses::default())).collect();
    let mut locals = std::mem::take(&mut function.locals);
    let mut numbers = Numbers { letters: &letters, places: Vec::new(), known, locals: &mut locals };
    walk::statements(&mut function.body, &mut numbers);
    function.locals = locals;
    read_characters(function, known, takes);
}

/// Which parameters of each function hold a `string` that it mostly asks which character it is.
pub(super) struct Takes(Vec<Vec<bool>>);

impl Takes {
    fn of(program: &mut Program, known: &Known) -> Self {
        let texts = |function: &Function| {
            let runs = !function.asynchronous && function.yields.is_none();

            function.locals[..function.parameters].iter().map(|kind| runs && *kind == Type::Text).collect()
        };
        let mut takes = Self(program.functions.iter().map(texts).collect());
        loop {
            let mut changed = false;
            for (id, function) in program.functions.iter_mut().enumerate() {
                let held = takes.0[id].iter().enumerate().filter(|(_, takes)| **takes);
                let mut letters: Letters = held.map(|(local, _)| (Local(local), Uses::default())).collect();
                if letters.is_empty() {
                    continue;
                }
                walk::statements(&mut function.body, &mut Count { letters: &mut letters, known, takes: &takes });
                each_set(&mut function.body, &mut |_, value| {
                    if let Expression::Local(from) = without_site(value)
                        && let Some(uses) = letters.get_mut(from)
                    {
                        uses.others -= 1;
                    }
                });
                for (local, uses) in letters {
                    if uses.cheap == 0 || uses.cheap < uses.others {
                        takes.0[id][local.0] = false;
                        changed = true;
                    }
                }
            }
            if !changed {
                return takes;
            }
        }
    }

    pub(super) fn has(&self, function: usize, parameter: Local) -> bool {
        self.0.get(function).is_some_and(|takes| takes.get(parameter.0) == Some(&true))
    }
}

/// The functions of the library that ask what a character is, or make one.
#[derive(Default)]
pub(super) struct Known {
    /// Each that asks whether every character is of a class, with the class as a pattern writes it.
    asks: HashMap<usize, Vec<u8>>,
    character: Option<usize>,
    /// The one that gives the characters of a text.
    pub characters: Option<usize>,
    repeat: Option<usize>,
    /// Each that writes a text in one case, and whether in the upper one.
    cases: HashMap<usize, bool>,
    substring: Option<usize>,
    parse: Option<usize>,
    unwraps: Vec<usize>,
}

impl Known {
    fn of(program: &Program) -> Self {
        let mut known = Self::default();
        for (id, function) in program.functions.iter().enumerate() {
            let runs = |symbol: &str| {
                let mut found = false;
                each_in(&function.body, &mut |node| {
                    found |= matches!(node, Node::Expression(Expression::Runtime(called, ..)) if *called == symbol);
                });

                found
            };
            match function.name.as_slice() {
                b"Int::toCharacter" if runs("sharp_mb_chr") => known.character = Some(id),
                b"StringMembers::characters" if runs("sharp_mb_str_split") => known.characters = Some(id),
                b"StringMembers::repeat" if runs("sharp_str_repeat") => known.repeat = Some(id),
                b"StringMembers::lowercase" if runs("sharp_mb_strtolower") => {
                    known.cases.insert(id, false);
                }
                b"StringMembers::uppercase" if runs("sharp_mb_strtoupper") => {
                    known.cases.insert(id, true);
                }
                b"Int::parse" => known.parse = Some(id),
                b"Result::unwrap" if function.returns == Some(Type::Int) => known.unwraps.push(id),
                name if name.starts_with(b"StringMembers::is") => {
                    if let [Statement::Return(Some(Expression::Call(each, values)))] = function.body.as_slice()
                        && program.functions[each.0].name == b"StringMembers::isEach"
                        && let [Expression::Local(Local(0)), Expression::Text(class), _] = values.as_slice()
                    {
                        known.asks.insert(id, class.clone());
                    }
                }
                _ if is_substring(function) => known.substring = Some(id),
                _ => {}
            }
        }

        known
    }

    /// Whether the expression joins a part of a text that is longer than a character.
    fn joins_cuts(&self, found: &Expression) -> bool {
        let Expression::Join(parts) = found else {
            return false;
        };
        let mut flat = Vec::new();
        super::flatten(parts, &mut flat);

        flat.iter().any(|part| self.cuts(part) && self.cuts_one(part).is_none())
    }

    /// Whether the expression cuts a part out of a text that can be read again.
    fn cuts(&self, found: &Expression) -> bool {
        matches!(without_site(found), Expression::Call(called, given)
            if Some(called.0) == self.substring && given.iter().all(reads_again))
    }

    /// The text and the place of the one character that the expression cuts out of it, where both can be read again.
    fn cuts_one<'found>(&self, found: &'found Expression) -> Option<(&'found Expression, &'found Expression)> {
        let Expression::Call(called, given) = without_site(found) else {
            return None;
        };
        let [text, start, Expression::Some(end)] = given.as_slice() else {
            return None;
        };
        let Expression::Binary(Binary::Add, Type::Int, from, by) = without_site(end) else {
            return None;
        };
        let is_next = without_site(from) == without_site(start) && matches!(without_site(by), Expression::Int(1));

        (Some(called.0) == self.substring && is_next && reads_again(text) && is_quiet(start)).then_some((text, start))
    }

    /// Whether the function asks its first argument what character it is, or repeats it, or writes it in one case.
    pub(super) fn asks_one(&self, called: FunctionId) -> bool {
        self.asks.get(&called.0).is_some_and(|class| is_of(class, &Expression::Int(0)).is_some())
            || Some(called.0) == self.repeat
            || self.cases.contains_key(&called.0)
    }

    pub(super) fn unwraps_one(&self, called: FunctionId) -> bool {
        self.unwraps.contains(&called.0)
    }

    pub(super) fn parses(&self, called: FunctionId) -> bool {
        Some(called.0) == self.parse
    }
}

/// Has the expression ask the number that the local holds, where it reads the character as the local's text.
pub(super) fn with_number(found: &mut Expression, letter: Local, known: &Known, locals: &mut Vec<Type>) {
    let letters = std::iter::once((letter, Uses::default())).collect();
    walk::expression(found, &mut Numbers { letters: &letters, places: Vec::new(), known, locals });
}

fn compare(operator: Binary, one: &Expression, other: i64) -> Expression {
    Expression::Binary(operator, Type::Int, Box::new(one.clone()), Box::new(Expression::Int(other)))
}

/// Whether the operator gives a `bool` for two characters.
pub(super) const fn is_comparison(operator: Binary) -> bool {
    matches!(
        operator,
        Binary::Equal
            | Binary::NotEqual
            | Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
    )
}

/// The comparison of two characters, each given as its number.
fn by_number(operator: Binary, sides: [Expression; 2]) -> Expression {
    // No other character starts with a byte that is ASCII, and no character at all comes before each of them.
    let is_short = |side: &Expression| matches!(side, Expression::Int(number) if (1..0x80).contains(&(number ^ ONE)));
    let first =
        |side| Expression::Binary(Binary::BitwiseAnd, Type::Int, Box::new(side), Box::new(Expression::Int(0xFF)));
    let order = |side| Expression::Runtime(ORDER, Type::Int, vec![side]);
    let [one, two] = match operator {
        Binary::Equal | Binary::NotEqual => sides,
        _ if sides.iter().any(is_short) => sides.map(first),
        _ => sides.map(order),
    };

    Expression::Binary(operator, Type::Int, Box::new(one), Box::new(two))
}

fn between(value: &Expression, first: u8, last: u8) -> Expression {
    let from = compare(Binary::GreaterOrEqual, value, i64::from(first));

    Expression::And(Box::new(from), Box::new(compare(Binary::LessOrEqual, value, i64::from(last))))
}

/// Whether the code point is ASCII, as one test: no other number has these bits alone.
fn is_short(point: &Expression) -> Expression {
    let others =
        Expression::Binary(Binary::BitwiseAnd, Type::Int, Box::new(point.clone()), Box::new(Expression::Int(!0x7F)));

    compare(Binary::Equal, &others, 0)
}

/// Whether the code point, which is ASCII, is of the class, or none for a class this does not know.
fn is_of(class: &[u8], point: &Expression) -> Option<Expression> {
    let either = |one, other| Expression::Or(Box::new(one), Box::new(other));
    let letter = || either(between(point, b'a', b'z'), between(point, b'A', b'Z'));

    Some(match class {
        br"\p{L}" => letter(),
        br"\p{Nd}" => between(point, b'0', b'9'),
        br"\p{L}\p{Nd}" => either(letter(), between(point, b'0', b'9')),
        br"\p{Lu}" => between(point, b'A', b'Z'),
        br"\p{Ll}" => between(point, b'a', b'z'),
        br"\p{Z}\t\n\x{0B}\f\r\x{1C}-\x{1F}" => either(between(point, 9, 13), between(point, 28, 32)),
        _ => return None,
    })
}

/// Makes the character of a code point below 128 from its number, with no call.
struct Characters<'program> {
    known: &'program Known,
    locals: &'program mut Vec<Type>,
}

impl Characters<'_> {
    /// Changes what is joined, and leaves the parts of a text as they are.
    fn parts(&mut self, joined: &mut Expression) {
        match joined {
            Expression::At(_, joined) => self.parts(joined),
            Expression::Join(parts) => parts.iter_mut().for_each(|part| self.parts(part)),
            part if self.known.cuts(part) => {}
            part => walk::expression(part, self),
        }
    }

    fn called(&self, found: &mut Expression, id: Option<usize>) -> Option<Vec<Expression>> {
        match found {
            Expression::Call(called, values) if Some(called.0) == id => Some(std::mem::take(values)),
            _ => None,
        }
    }
}

impl Change for Characters<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Expression::Binary(operator, Type::Text, one, two) = found
            && is_comparison(*operator)
        {
            walk::expression(one, self);
            walk::expression(two, self);
            let is_one =
                |text: &Expression| matches!(without_site(text), Expression::Text(text) if number(text).is_some());
            if (is_at(one) && (is_at(two) || is_one(two))) || (is_at(two) && is_one(one)) {
                let mut sides = [one, two].map(|side| std::mem::replace(&mut **side, Expression::Bool(false)));
                sides.iter_mut().for_each(as_number);
                *found = by_number(*operator, sides);
            }

            return true;
        }
        // Parts of a text that are joined go from where they lie to the new one.
        if self.known.joins_cuts(found) {
            self.parts(found);

            return true;
        }
        if let Some((text, start)) = self.known.cuts_one(found) {
            let letter = held(self.locals);
            let number = Expression::Runtime(AT, Type::Int, vec![text.clone(), start.clone()]);
            let is_there = compare(Binary::GreaterOrEqual, &Expression::Local(letter), 0);
            let call = std::mem::replace(found, Expression::Bool(false));
            let cut = Expression::Conditional(Box::new(is_there), Box::new(text_of(letter)), Box::new(call));
            *found = after(letter, number, cut);

            return true;
        }
        let Expression::Call(called, given) = found else {
            return false;
        };
        let called = *called;
        if Some(called.0) == self.known.repeat
            && let [one, times] = given.as_mut_slice()
            && let Expression::Text(text) = without_site(one)
            && let Some(number) = number(text).filter(|number| *number != 0)
        {
            let (one, mut times) = (one.clone(), std::mem::replace(times, Expression::Int(0)));
            walk::expression(&mut times, self);
            *found = repeated(Expression::Int(number), times, (called, one), self.locals);

            return true;
        }
        let Some(mut values) = self.called(found, self.known.character) else {
            return false;
        };
        for value in &mut values {
            walk::expression(value, self);
        }
        let point = held(self.locals);
        let number = Expression::Binary(
            Binary::BitwiseOr,
            Type::Int,
            Box::new(Expression::Local(point)),
            Box::new(Expression::Int(ONE)),
        );
        let short = is_short(&Expression::Local(point));
        let short = Expression::Conditional(
            Box::new(short),
            Box::new(Expression::Runtime(TEXT, Type::Text, vec![number])),
            Box::new(Expression::Call(called, vec![Expression::Local(point)])),
        );
        *found = after(point, values.swap_remove(0), short);

        true
    }
}

/// Asks what class a text of one ASCII character is of with no call.
struct Classes<'program> {
    known: &'program Known,
    locals: &'program mut Vec<Type>,
}

impl Change for Classes<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let point = Local(self.locals.len());
        let Expression::Call(called, values) = found else {
            return false;
        };
        let (Some(class), Some(text)) = (self.known.asks.get(&called.0), values.first_mut()) else {
            return false;
        };
        let Some(is) = is_of(class, &Expression::Local(point)) else {
            return false;
        };
        // The number of a letter was asked already.
        if part(text).is_some() {
            return false;
        }
        self.locals.push(Type::Int);
        walk::expression(text, self);
        let set = if let Expression::Local(_) = without_site(text) {
            None
        } else {
            self.locals.push(Type::Text);
            let held = Local(self.locals.len() - 1);
            let value = std::mem::replace(text, Expression::Local(held));

            Some(Expression::Assign(held, Box::new(value)))
        };
        let byte = Expression::Runtime(BYTE, Type::Int, vec![text.clone()]);
        let short = compare(Binary::GreaterOrEqual, &Expression::Local(point), 0);
        let call = std::mem::replace(found, Expression::Bool(false));
        let either = Expression::Conditional(Box::new(short), Box::new(is), Box::new(call));
        let asked = after(point, byte, either);
        *found = match set {
            Some(set) => Expression::Then(Box::new(set), Box::new(asked)),
            None => asked,
        };

        true
    }
}

/// A new local for an `int`.
fn held(locals: &mut Vec<Type>) -> Local {
    locals.push(Type::Int);

    Local(locals.len() - 1)
}

/// The expression, once the local holds the value.
fn after(local: Local, value: Expression, then: Expression) -> Expression {
    Expression::Then(Box::new(Expression::Assign(local, Box::new(value))), Box::new(then))
}

/// Calls `found` with each local that a statement sets, and what to.
fn each_set(statements: &mut [Statement], found: &mut dyn FnMut(Local, &mut Expression)) {
    fn assigned(value: &mut Expression, found: &mut dyn FnMut(Local, &mut Expression)) {
        match value {
            Expression::At(_, value) => assigned(value, found),
            Expression::Assign(local, value) => found(*local, value),
            _ => {}
        }
    }

    for statement in statements {
        match statement {
            Statement::Set(local, value) => found(*local, value),
            Statement::Evaluate(value) => assigned(value, found),
            Statement::If { then, otherwise, .. } => {
                each_set(then, found);
                each_set(otherwise, found);
            }
            Statement::Loop { body, step, .. } => {
                each_set(body, found);
                each_set(step, found);
            }
            Statement::Try { body, catches, finally } => {
                each_set(body, found);
                for catch in catches {
                    each_set(&mut catch.body, found);
                }
                each_set(finally, found);
            }
            _ => {}
        }
    }
}

/// Whether the value is one character or none, whose number is known, and of which each local in `letters` is one.
/// Calls `named` with each of those.
fn is_letter(value: &Expression, letters: &Letters, known: &Known, named: &mut dyn FnMut(Local)) -> bool {
    match value {
        value if is_at(value) => true,
        Expression::At(_, value) | Expression::Then(_, value) => is_letter(value, letters, known, named),
        Expression::Conditional(_, then, otherwise) => {
            is_letter(then, letters, known, named) && is_letter(otherwise, letters, known, named)
        }
        Expression::Text(text) => number(text).is_some(),
        Expression::Runtime(TEXT, ..) => true,
        Expression::Call(called, _) => Some(called.0) == known.character,
        Expression::Local(local) if letters.contains_key(local) => {
            named(*local);
            true
        }
        _ => place_of(value).is_some(),
    }
}

/// Whether the expression gives the character at a place of a text, as [`Characters`] writes it.
fn is_at(value: &Expression) -> bool {
    let Expression::Then(reads, cut) = without_site(value) else {
        return false;
    };

    matches!(&**reads, Expression::Assign(_, number) if matches!(**number, Expression::Runtime(AT, ..)))
        && matches!(&**cut, Expression::Conditional(_, text, _) if part(text).is_some())
}

/// Has the expression, which [`is_letter`] knows, give the number.
fn as_number(value: &mut Expression) {
    match value {
        Expression::At(_, value) | Expression::Then(_, value) => as_number(value),
        Expression::Conditional(_, then, otherwise) => {
            as_number(then);
            as_number(otherwise);
        }
        Expression::Text(text) => *value = Expression::Int(number(text).unwrap_or_default()),
        Expression::Runtime(TEXT, _, values) => *value = values.swap_remove(0),
        Expression::Call(..) => {
            let text = std::mem::replace(value, Expression::Int(0));
            *value = Expression::Runtime(OF_TEXT, Type::Int, vec![text]);
        }
        _ => {}
    }
}

fn hold(function: &mut Function, known: &Known, takes: &Takes) {
    let mut writes = vec![0usize; function.locals.len()];
    each_in(&function.body, &mut |node| each_written(node, &mut |local| writes[local.0] += 1));
    let mut sets = vec![0usize; function.locals.len()];
    each_set(&mut function.body, &mut |local, _| sets[local.0] += 1);
    let texts = function.locals.iter().enumerate().skip(function.parameters);
    let mut letters: Letters = texts
        .filter(|(local, kind)| **kind == Type::Text && sets[*local] > 0 && sets[*local] == writes[*local])
        .map(|(local, _)| (Local(local), Uses::default()))
        .collect();
    loop {
        let mut others = Vec::new();
        each_set(&mut function.body, &mut |local, value| {
            if letters.contains_key(&local) && !is_letter(value, &letters, known, &mut |_| {}) {
                others.push(local);
            }
        });
        if !others.is_empty() {
            letters.retain(|local, _| !others.contains(local));
            continue;
        }
        if letters.is_empty() {
            return;
        }
        for uses in letters.values_mut() {
            *uses = Uses::default();
        }
        walk::statements(&mut function.body, &mut Count { letters: &mut letters, known, takes });
        let mut given = Vec::new();
        each_set(&mut function.body, &mut |local, value| {
            if letters.contains_key(&local) {
                is_letter(value, &letters, known, &mut |from| given.push(from));
            }
        });
        for from in given {
            if let Some(uses) = letters.get_mut(&from) {
                uses.others -= 1;
                uses.given += 1;
            }
        }
        let count = letters.len();
        letters.retain(|_, uses| uses.cheap + uses.given > 0 && uses.cheap >= uses.others);
        if letters.len() == count {
            break;
        }
    }
    let mut places = Vec::new();
    each_set(&mut function.body, &mut |local, value| {
        if letters.contains_key(&local) {
            places.extend(place_of(value));
        }
    });
    for local in letters.keys() {
        function.locals[local.0] = Type::Int;
    }
    let mut locals = std::mem::take(&mut function.locals);
    let mut numbers = Numbers { letters: &letters, places, known, locals: &mut locals };
    walk::statements(&mut function.body, &mut numbers);
    function.locals = locals;
    each_set(&mut function.body, &mut |local, value| {
        if letters.contains_key(&local) {
            as_number(value);
        }
    });
}

type Letters = HashMap<Local, Uses>;

/// How many places read the character for what its number says, how many need the `string`, and how many give it to
/// another letter.
#[derive(Default)]
struct Uses {
    cheap: usize,
    others: usize,
    given: usize,
}

/// A call of the library that a letter's number answers.
enum Asked {
    /// Whether it is of the class.
    Is(Local, Vec<u8>),
    /// The `int` its digit writes.
    Digit(Local),
    Repeat(Local),
    /// It in one case, and whether in the upper one.
    Case(Local, bool),
}

fn asked(found: &Expression, letters: &Letters, known: &Known) -> Option<Asked> {
    let Expression::Call(called, values) = found else {
        return None;
    };
    if let Some(class) = known.asks.get(&called.0) {
        is_of(class, &Expression::Int(0))?;

        return Some(Asked::Is(letter(values.first()?, letters)?, class.clone()));
    }
    if Some(called.0) == known.repeat {
        return Some(Asked::Repeat(letter(values.first()?, letters)?));
    }
    if let Some(is_upper) = known.cases.get(&called.0) {
        return Some(Asked::Case(letter(values.first()?, letters)?, *is_upper));
    }
    if known.unwraps.contains(&called.0)
        && let Expression::Call(parse, values) = without_site(values.first()?)
        && Some(parse.0) == known.parse
        && let [text, Expression::Int(10)] = values.as_slice()
    {
        return Some(Asked::Digit(letter(text, letters)?));
    }

    None
}

/// The place the expression reads the next character of a text at.
fn place_of(value: &Expression) -> Option<Local> {
    match without_site(value) {
        Expression::Mutate(symbol, place, ..) if *symbol == NEXT_TEXT => match **place {
            Place::Local(place) => Some(place),
            _ => None,
        },
        _ => None,
    }
}

/// The local, when it is a letter.
fn letter(value: &Expression, letters: &Letters) -> Option<Local> {
    match without_site(value) {
        Expression::Local(local) if letters.contains_key(local) => Some(*local),
        _ => None,
    }
}

/// The letter whose first code point the expression reads, as the front end writes `letter.codePoints()[0]`.
fn point_of(found: &Expression, letters: &Letters) -> Option<Local> {
    let Expression::Then(first, second) = found else {
        return None;
    };
    let (Expression::Assign(text, source), Expression::Conditional(none, ..)) = (&**first, &**second) else {
        return None;
    };
    let Expression::Binary(Binary::Less, Type::Int, point, _) = &**none else {
        return None;
    };
    let Expression::Assign(_, point) = &**point else {
        return None;
    };
    let reads = matches!(&**point, Expression::Runtime(FIRST_POINT, _, values)
        if matches!(values.as_slice(), [value] if *without_site(value) == Expression::Local(*text)));

    letter(source, letters).filter(|_| reads)
}

/// The numbers of the two sides of a comparison, when one is a letter and the other a letter, a text the source writes, or
/// one that can be read where it stands.
fn compared(found: &Expression, letters: &Letters) -> Option<[Expression; 2]> {
    let Expression::Binary(operator, Type::Text, left, right) = found else {
        return None;
    };
    if !is_comparison(*operator) {
        return None;
    }
    let is_equality = matches!(operator, Binary::Equal | Binary::NotEqual);
    let side = |value: &Expression| match without_site(value) {
        Expression::Text(text) => number(text).map(Expression::Int),
        value if let Some(letter) = letter(value, letters) => Some(Expression::Local(letter)),
        value if names_letter(value, letters) => None,
        value if is_at(value) => {
            let mut number = value.clone();
            as_number(&mut number);

            Some(number)
        }
        value if let Some(number) = part(value) => is_quiet(number).then(|| number.clone()),
        // A longer text has no number, so nothing says where it stands in the order.
        value => {
            (is_equality && reads_again(value)).then(|| Expression::Runtime(OF_SHORT, Type::Int, vec![value.clone()]))
        }
    };
    letter(left, letters).or_else(|| letter(right, letters))?;

    Some([side(left)?, side(right)?])
}

fn names_letter(value: &Expression, letters: &Letters) -> bool {
    let mut names = false;
    each(value, &mut |node| {
        names |= matches!(node, Node::Expression(Expression::Local(local)) if letters.contains_key(local));
    });

    names
}

/// The letter whose number the expression asks of its text.
fn number_of(found: &Expression, letters: &Letters) -> Option<Local> {
    match found {
        Expression::Runtime(OF_SHORT, _, given) => letter(given.first()?, letters),
        _ => None,
    }
}

/// The letter that the expression looks for in a text, and what looks for its number.
fn sought(found: &Expression, letters: &Letters) -> Option<(Local, &'static str)> {
    let Expression::Runtime(symbol, _, given) = found else {
        return None;
    };
    let (_, seeks) = SEEKS.iter().find(|(seeks, _)| seeks == symbol)?;

    Some((letter(given.get(1)?, letters)?, *seeks))
}

struct Count<'letters> {
    letters: &'letters mut Letters,
    known: &'letters Known,
    takes: &'letters Takes,
}

impl Count<'_> {
    fn cheap(&mut self, letter: Local) {
        if let Some(uses) = self.letters.get_mut(&letter) {
            uses.cheap += 1;
        }
    }
}

impl Change for Count<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Some(local) = point_of(found, self.letters).or_else(|| number_of(found, self.letters)) {
            self.cheap(local);
            return true;
        }
        if let Some(sides) = compared(found, self.letters) {
            for side in sides {
                if let Expression::Local(local) = side {
                    self.cheap(local);
                }
            }
            return true;
        }
        if let Some(asked) = asked(found, self.letters, self.known) {
            let (Asked::Is(local, _) | Asked::Digit(local) | Asked::Repeat(local) | Asked::Case(local, _)) = asked;
            self.cheap(local);
            if let Expression::Call(_, values) = found {
                for value in values.iter_mut().skip(1) {
                    walk::expression(value, self);
                }
            }
            return true;
        }
        if let Some((local, _)) = sought(found, self.letters) {
            self.cheap(local);
            if let Expression::Runtime(_, _, given) = found {
                walk::expression(&mut given[0], self);
            }
            return true;
        }
        match found {
            Expression::Join(parts) => {
                for part in parts {
                    match letter(part, self.letters) {
                        Some(local) => self.cheap(local),
                        None => walk::expression(part, self),
                    }
                }

                true
            }
            Expression::Lookup(table, key, Type::Text, _) | Expression::Has(table, key, Type::Text) => {
                walk::expression(table, self);
                match letter(key, self.letters) {
                    Some(local) => self.cheap(local),
                    None => walk::expression(key, self),
                }

                true
            }
            Expression::Call(called, values) => {
                for (place, value) in values.iter_mut().enumerate() {
                    match letter(value, self.letters) {
                        Some(local) if self.takes.has(called.0, Local(place)) => self.cheap(local),
                        _ => walk::expression(value, self),
                    }
                }

                true
            }
            Expression::Local(local) => {
                if let Some(uses) = self.letters.get_mut(local) {
                    uses.others += 1;
                }

                true
            }
            _ => false,
        }
    }
}

struct Numbers<'letters> {
    letters: &'letters Letters,
    /// The locals that hold how far the loops of the letters have read their texts.
    places: Vec<Local>,
    known: &'letters Known,
    locals: &'letters mut Vec<Type>,
}

impl Numbers<'_> {
    /// Changes what the call passes, and not the call.
    fn parts(&mut self, call: &mut Expression) {
        if let Expression::Call(_, values) = call {
            for value in values {
                walk::expression(value, self);
            }
        }
    }

    /// What answers the call, whose own code runs only where the number of the letter does not.
    fn answered(&mut self, asked: Asked, found: &mut Expression) {
        let (Asked::Is(local, _) | Asked::Digit(local) | Asked::Repeat(local) | Asked::Case(local, _)) = asked;
        let point = Expression::Binary(
            Binary::BitwiseXor,
            Type::Int,
            Box::new(Expression::Local(local)),
            Box::new(Expression::Int(ONE)),
        );
        let mut call = std::mem::replace(found, Expression::Int(0));
        let either = |one, two, three| Expression::Conditional(Box::new(one), Box::new(two), Box::new(three));
        match asked {
            Asked::Is(_, class) => {
                self.parts(&mut call);
                let Some(is) = is_of(&class, &point) else {
                    return;
                };
                *found = either(is_short(&point), is, call);
            }
            Asked::Digit(_) => {
                self.parts(&mut call);
                *found = either(between(&point, b'0', b'9'), compare(Binary::Subtract, &point, 48), call);
            }
            Asked::Case(_, is_upper) => {
                self.parts(&mut call);
                let (first, last) = if is_upper { (b'a', b'z') } else { (b'A', b'Z') };
                let letter = Expression::Local(local);
                let other = Expression::Binary(
                    Binary::BitwiseXor,
                    Type::Int,
                    Box::new(letter.clone()),
                    Box::new(Expression::Int(CASE)),
                );
                let number = either(between(&point, first, last), other, letter);
                *found = either(is_short(&point), Expression::Runtime(TEXT, Type::Text, vec![number]), call);
            }
            Asked::Repeat(_) => {
                let Expression::Call(called, mut values) = call else {
                    return;
                };
                let mut times = values.swap_remove(1);
                walk::expression(&mut times, self);
                *found = repeated(Expression::Local(local), times, (called, text_of(local)), self.locals);
            }
        }
    }
}

impl Change for Numbers<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Some(asked) = asked(found, self.letters, self.known) {
            self.answered(asked, found);

            return true;
        }
        if let Some(local) = point_of(found, self.letters) {
            let Expression::Then(first, second) = std::mem::replace(found, Expression::Bool(false)) else {
                return false;
            };
            let mut second = *second;
            if let (Expression::Assign(text, _), Expression::Conditional(none, other, _)) = (*first, &mut second) {
                if let Expression::Binary(.., point, _) = &mut **none
                    && let Expression::Assign(_, point) = &mut **point
                {
                    **point = Expression::Runtime(POINT, Type::Int, vec![Expression::Local(local)]);
                }
                let read = std::mem::replace(&mut **other, Expression::Bool(false));
                let held = Expression::Assign(text, Box::new(text_of(local)));
                **other = Expression::Then(Box::new(held), Box::new(read));
            }
            *found = second;

            return true;
        }
        if let Some(sides) = compared(found, self.letters)
            && let Expression::Binary(operator, ..) = found
        {
            *found = by_number(*operator, sides);

            return true;
        }
        if let Some(local) = number_of(found, self.letters) {
            *found = Expression::Local(local);

            return true;
        }
        if let Some((local, seeks)) = sought(found, self.letters)
            && let Expression::Runtime(symbol, _, given) = found
        {
            *symbol = seeks;
            given.truncate(3);
            for part in given.iter_mut() {
                walk::expression(part, self);
            }
            given[1] = Expression::Local(local);

            return true;
        }
        if let Expression::Local(local) = found
            && self.letters.contains_key(local)
        {
            *found = text_of(*local);

            return true;
        }
        if let Some(place) = place_of(found)
            && self.places.contains(&place)
            && let Expression::Mutate(symbol, _, _, returns) = found
        {
            *symbol = NEXT;
            *returns = Some(Type::Int);
        }

        false
    }
}

/// The text of the character that is `number` as often as `times` says. A longer text is one copy of many bytes at once,
/// which the function of the library makes from the `text`.
fn repeated(
    number: Expression,
    times: Expression,
    (called, text): (FunctionId, Expression),
    locals: &mut Vec<Type>,
) -> Expression {
    let count = held(locals);
    let is_count = between(&Expression::Local(count), 0, 0xFF);
    let short = Expression::Runtime(REPEAT, Type::Text, vec![number, Expression::Local(count)]);
    let call = Expression::Call(called, vec![text, Expression::Local(count)]);

    after(count, times, Expression::Conditional(Box::new(is_count), Box::new(short), Box::new(call)))
}

fn text_of(letter: Local) -> Expression {
    Expression::Runtime(TEXT, Type::Text, vec![Expression::Local(letter)])
}

/// The number of the letter that the text is.
pub(super) fn part(value: &Expression) -> Option<&Expression> {
    match without_site(value) {
        Expression::Runtime(TEXT, _, values) => values.first(),
        _ => None,
    }
}

/// Whether the text can be read twice where it stands, as an element of a list can.
fn reads_again(text: &Expression) -> bool {
    match without_site(text) {
        Expression::Index(list, index, _) => reads_again(list) && is_quiet(index),
        text => is_quiet(text),
    }
}

/// Whether the function is `substring`, which gives the characters between two places, or up to the end of the text.
pub(super) fn is_substring(function: &Function) -> bool {
    let local = |value: &Expression, place| *without_site(value) == Expression::Local(Local(place));
    let mut statements = function.body.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
    let (Some(Statement::Set(_, stop)), Some(Statement::If { then, .. }), Some(Statement::Return(Some(part))), None) =
        (statements.next(), statements.next(), statements.next(), statements.next())
    else {
        return false;
    };
    let refuses = matches!(then.last(), Some(Statement::Throw(_)));
    let ends = matches!(without_site(stop), Expression::Conditional(none, ..)
        if matches!(without_site(none), Expression::IsNull(_)));

    function.name.ends_with(b"StringMembers::substring")
        && refuses
        && ends
        && matches!(without_site(part), Expression::Runtime("sharp_mb_substr", _, given)
            if matches!(given.as_slice(), [text, start, ..] if local(text, 0) && local(start, 1)))
}

/// A loop over the characters of a text that stays the same.
#[derive(Clone, Copy)]
pub(super) struct Walk<'context> {
    /// The local that holds how far it is, or the length of the text once it is done.
    place: Local,
    start: PointerValue<'context>,
    length: IntValue<'context>,
}

/// A text that a loop only adds to, whose end is in a register until the loop is done or a call reads the text.
#[derive(Clone, Copy)]
pub(super) struct Growing<'context> {
    pub local: Local,
    /// The slot of the place that the next byte goes to.
    end: PointerValue<'context>,
    /// The slot of the last such place with room for a word, or null where the text has no room of its own.
    last: PointerValue<'context>,
    /// Room on the stack for a text of a word or two at most, which becomes a text once the loop is done or it is longer.
    short: Option<PointerValue<'context>>,
}

/// The words of that room, the last of them only so that every byte before it has a word of room.
const SHORT_WORDS: u32 = 3;

/// The most parts of a text that go to its end one by one.
const MOST_APART: usize = 8;

/// Whether the parts are few enough to go to the end of a text one by one.
pub(super) fn go_apart(parts: &[&Expression]) -> bool {
    parts.len() <= MOST_APART && parts.iter().all(|part| is_one(part) || is_text(part))
}

/// Whether the part is a text the source writes.
fn is_text(part: &Expression) -> bool {
    matches!(without_site(part), Expression::Text(_))
}

/// The local that the value adds parts to the text of, with those parts.
pub(super) fn added_to(value: &Expression) -> Option<(Local, Vec<&Expression>)> {
    let Expression::Join(parts) = without_site(value) else {
        return None;
    };
    let mut flat = Vec::new();
    super::flatten(parts, &mut flat);
    let (first, added) = flat.split_first()?;

    match without_site(first) {
        Expression::Local(local) => Some((*local, added.to_vec())),
        _ => None,
    }
}

/// Whether [`Writer::append_one`] adds the part of a text.
fn is_one(part: &Expression) -> bool {
    match part {
        Expression::At(_, part) | Expression::Then(_, part) => is_one(part),
        // A choice of two texts the source writes needs no text made.
        Expression::Conditional(_, one, two) => {
            let beside = |one, two| is_one(one) && (is_one(two) || is_text(two) && !is_text(one));

            beside(one, two) || beside(two, one)
        }
        Expression::Text(text) => number(text).is_some(),
        _ => true,
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The walk over the characters of a text that the loop is, which writes neither the text nor, but for the walk, its
    /// place. The loop then reads once where the text starts and ends.
    pub(super) fn walk_of(&self, turns: Turns<'body>, written: &[Local]) -> Result<Option<Walk<'context>>, Failure> {
        let Expression::Binary(Binary::GreaterOrEqual, Type::Int, place, end) = without_site(turns.condition) else {
            return Ok(None);
        };
        let (Expression::Local(place), Expression::Int(0)) = (without_site(place), without_site(end)) else {
            return Ok(None);
        };
        let (mut named, mut text) = (0, None);
        turns.each(&mut |node| {
            each_named(node, &mut |local| named += usize::from(local == *place));
            if let Node::Expression(Expression::Mutate(symbol, at, values, _)) = node
                && [NEXT, NEXT_BYTE, NEXT_POINT].contains(symbol)
                && **at == Place::Local(*place)
                && let [Expression::Local(local)] = values.as_slice()
                && !written.contains(local)
            {
                text = Some(*local);
            }
        });
        // The condition, and the one step.
        let Some(text) = text.filter(|_| named == 2 && turns.test_first) else {
            return Ok(None);
        };
        let held = self.load(text.0)?.into_pointer_value();
        let [start, length] = self.held_text(held)?;

        Ok(Some(Walk { place: *place, start: start.into_pointer_value(), length: length.into_int_value() }))
    }

    /// Whether the walk has a character left, for the condition of the loop that is one.
    pub(super) fn walks_on(&self, condition: &Expression) -> Result<Option<IntValue<'context>>, Failure> {
        let Expression::Binary(Binary::GreaterOrEqual, _, place, _) = without_site(condition) else {
            return Ok(None);
        };
        let Some(walk) = self.walk_at(place) else {
            return Ok(None);
        };
        let at = self.load(walk.place.0)?.into_int_value();

        Ok(Some(self.builder.build_int_compare(IntPredicate::ULT, at, walk.length, "")?))
    }

    fn walk_at(&self, place: &Expression) -> Option<Walk<'context>> {
        let Expression::Local(place) = without_site(place) else {
            return None;
        };

        self.walks.iter().find(|walk| walk.place == *place).copied()
    }

    /// The place `count` bytes on, which is below 0 at the end, but for a loop that knows where that is.
    fn place_after(
        &self,
        at: IntValue<'context>,
        length: IntValue<'context>,
        walks: bool,
    ) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let next = self.builder.build_int_nuw_add(at, integer.const_int(1, false), "")?;
        if walks {
            return Ok(next);
        }
        let ends = self.builder.build_int_compare(IntPredicate::EQ, next, length, "")?;

        Ok(self.builder.build_select(ends, integer.const_all_ones(), next, "")?.into_int_value())
    }

    /// The byte of the text at the place, which moves to the next one.
    pub(super) fn next_byte(
        &mut self,
        place: &'body Place,
        text: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let Place::Local(local) = place else {
            return Err(Failure::new("a walk over a text whose place is no local"));
        };
        let integer = self.context.i64_type();
        let byte = self.context.i8_type();
        let walk = self.walk_at(&Expression::Local(*local));
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let [start, length] = match walk {
            Some(walk) => [walk.start.into(), walk.length.into()],
            None => self.held_text(text.into_pointer_value())?,
        };
        let at = self.load(local.0)?.into_int_value();
        // SAFETY: the loop goes on while the place is one of the text's.
        let start = unsafe { self.builder.build_in_bounds_gep(byte, start.into_pointer_value(), &[at], "")? };
        let read = self.builder.build_load(byte, start, "")?.into_int_value();
        let next = self.place_after(at, length.into_int_value(), walk.is_some())?;
        self.store(self.locals[local.0], next.into())?;
        self.let_go(text, lent)?;

        Ok(self.builder.build_int_z_extend(read, integer, "")?.into())
    }

    /// The next character of the text at the place, or its code point, as the function `symbol` gives it. One of one byte
    /// is read where it lies.
    pub(super) fn next_letter(
        &mut self,
        symbol: &'static str,
        place: &'body Place,
        text: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let Place::Local(local) = place else {
            return Err(Failure::new("a walk over a text whose place is no local"));
        };
        let integer = self.context.i64_type();
        let byte = self.context.i8_type();
        let walk = self.walk_at(&Expression::Local(*local));
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let [start, length] = match walk {
            Some(walk) => [walk.start.into(), walk.length.into()],
            None => self.held_text(text.into_pointer_value())?,
        };
        let at = self.load(local.0)?.into_int_value();
        // SAFETY: the loop goes on while the place is one of the text's.
        let start = unsafe { self.builder.build_in_bounds_gep(byte, start.into_pointer_value(), &[at], "")? };
        let first = self.builder.build_load(byte, start, "")?.into_int_value();
        let short = self.builder.build_int_compare(IntPredicate::SGE, first, byte.const_zero(), "")?;
        let (one, more, after) = (self.block("one"), self.block("more"), self.block("after"));
        self.expect(short, one, more)?;

        self.builder.position_at_end(one);
        let next = self.place_after(at, length.into_int_value(), walk.is_some())?;
        self.store(self.locals[local.0], next.into())?;
        let bytes = self.builder.build_int_z_extend(first, integer, "")?;
        let size = if symbol == NEXT { 1 << LENGTH } else { 0 };
        let whole = self.builder.build_or(bytes, integer.const_int(size, false), "")?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(more);
        let slot = self.locals[local.0];
        let moved = self.give_slot(slot)?;
        let function = self.letter_function(symbol, &[moved.into(), text], Some(Type::Int));
        let read = self.called(function, &[moved.into(), text.into()])?.into_int_value();
        self.take_slot(slot, moved)?;
        if let Some(walk) = walk {
            let place = self.load(local.0)?.into_int_value();
            let ends = self.builder.build_int_compare(IntPredicate::SLT, place, integer.const_zero(), "")?;
            let place = self.builder.build_select(ends, walk.length, place, "")?;
            self.store(slot, place)?;
        }
        let more = self.current()?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        phi.add_incoming(&[(&whole, one), (&read, more)]);
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value())
    }

    /// The first byte of the text, where that is one below 128 and, where it `is_one`, the only one. Any other text gives
    /// what the runtime says, or a number below 0 where it `is_one`.
    pub(super) fn first_byte(
        &mut self,
        text: &'body Expression,
        is_one: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let byte = self.context.i8_type();
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let [start, length] = self.held_text(text.into_pointer_value())?;
        let one = integer.const_int(1, false);
        let compare = if is_one { IntPredicate::EQ } else { IntPredicate::UGE };
        let has = self.builder.build_int_compare(compare, length.into_int_value(), one, "")?;
        let (from, reads, after) = (self.current()?, self.block("reads"), self.block("after"));
        let other = if is_one { after } else { self.block("other") };
        self.expect(has, reads, other)?;
        self.builder.position_at_end(reads);
        let first = self.builder.build_load(byte, start.into_pointer_value(), "")?.into_int_value();
        // A byte from 128 on is a number below 0.
        let first = self.builder.build_int_s_extend(first, integer, "")?;
        let mut incoming = Vec::new();
        if is_one {
            self.builder.build_unconditional_branch(after)?;
            incoming.extend([(first, reads), (integer.const_all_ones(), from)]);
        } else {
            let short = self.builder.build_int_compare(IntPredicate::SGE, first, integer.const_zero(), "")?;
            self.expect(short, after, other)?;
            self.builder.position_at_end(other);
            let function = self.letter_function(FIRST_POINT, &[text], Some(Type::Int));
            let read = self.called(function, &[text.into()])?.into_int_value();
            self.builder.build_unconditional_branch(after)?;
            incoming.extend([(first, reads), (read, other)]);
        }
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        for (value, block) in incoming {
            phi.add_incoming(&[(&value, block)]);
        }
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value())
    }

    /// The number of the character that a text of few bytes is, or -1 for any other text.
    pub(super) fn letter_of(&mut self, text: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let object = text.into_pointer_value();
        let (asks, short, reads, calls, after) =
            (self.block("asks"), self.block("short"), self.block("reads"), self.block("calls"), self.block("after"));
        let there = self.builder.build_is_not_null(object, "")?;
        let from = self.current()?;
        self.expect(there, asks, after)?;
        self.builder.position_at_end(asks);
        let [start, length] = self.held_text(object)?;
        let length = length.into_int_value();
        let is_short =
            self.builder.build_int_compare(IntPredicate::ULE, length, integer.const_int(SHORT, false), "")?;
        self.expect(is_short, short, after)?;
        self.builder.position_at_end(short);
        // The word of such a text has no byte past its end.
        let table = super::measured::inline_text(self.context, self.module).as_pointer_value();
        let is_beside = self.builder.build_int_compare(IntPredicate::EQ, self.table_of(object)?, table, "")?;
        self.expect(is_beside, reads, calls)?;
        self.builder.position_at_end(reads);
        let word = self.builder.build_load(integer, start.into_pointer_value(), "")?.into_int_value();
        let size = self.builder.build_left_shift(length, integer.const_int(LENGTH, false), "")?;
        let read = self.builder.build_or(word, size, "")?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(calls);
        let function = self.letter_function(OF_SHORT, &[text], Some(Type::Int));
        let called = self.called(function, &[text.into()])?.into_int_value();
        let called_in = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let none = integer.const_all_ones();
        let number = self.builder.build_phi(integer, "")?;
        number.add_incoming(&[(&none, from), (&none, asks), (&read, reads), (&called, called_in)]);
        self.let_go(text, lent)?;

        Ok(number.as_basic_value())
    }

    /// What the number of a character is in the order of the bytes: the first of them highest, and then how many.
    pub(super) fn letter_order(&mut self, letter: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let (integer, bytes) = (self.context.i64_type(), self.context.i32_type());
        let letter = self.value(letter)?.into_int_value();
        let length = self.builder.build_right_shift(letter, integer.const_int(LENGTH, false), false, "")?;
        let first = self.builder.build_int_truncate(letter, bytes, "")?;
        let swapped = self.intrinsic("llvm.bswap", &[first.into()])?.into_int_value();
        let swapped = self.builder.build_int_z_extend(swapped, integer, "")?;
        let above = self.builder.build_left_shift(swapped, integer.const_int(8, false), "")?;

        Ok(self.builder.build_or(above, length, "")?.into())
    }

    /// The code point of the character that is one number, or below 0 for one that is not UTF-8.
    pub(super) fn letter_point(&mut self, letter: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let letter = self.value(letter)?.into_int_value();
        let point = self.builder.build_xor(letter, integer.const_int(1 << LENGTH, false), "")?;
        let short = self.builder.build_int_compare(IntPredicate::ULT, point, integer.const_int(0x80, false), "")?;
        let (from, more, after) = (self.current()?, self.block("more"), self.block("after"));
        self.expect(short, after, more)?;
        self.builder.position_at_end(more);
        let function = self.letter_function(POINT, &[letter.into()], Some(Type::Int));
        let read = self.called(function, &[letter.into()])?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        phi.add_incoming(&[(&point, from), (&read, more)]);

        Ok(phi.as_basic_value())
    }

    /// The table of a text that grew, which keeps room for more bytes.
    fn grown_table(&self) -> PointerValue<'context> {
        let grown = self.module.get_global("sharp_grown_text").unwrap_or_else(|| {
            let grown = self.module.add_global(layouts::table(self.context), None, "sharp_grown_text");
            grown.set_constant(true);

            grown
        });

        grown.as_pointer_value()
    }

    /// Whether the text grew and has no other holder, so bytes are added where it is.
    fn is_growing(&self, text: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let table = self.table_of(text)?;
        let has_room = self.builder.build_int_compare(IntPredicate::EQ, table, self.grown_table(), "")?;

        Ok(self.builder.build_and(has_room, self.held_alone(text)?, "")?)
    }

    /// Has the loop ahead, which only adds to the text of the local, know where the next byte goes. The text forgets what
    /// its bytes are, so nothing has to say so at each of them.
    pub(super) fn grows_from_here(&self, local: Local) -> Result<Growing<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        // A function that pauses keeps no room from one run to the next.
        let short = match self.coroutine {
            Some(_) => None,
            None => Some(self.room(self.context.i64_type().array_type(SHORT_WORDS).into())?),
        };
        let growing = Growing { local, end: self.room(pointer.into())?, last: self.room(pointer.into())?, short };
        self.grows_again(growing)?;

        Ok(growing)
    }

    /// Works out again where the next byte goes, after a call changed the text.
    pub(super) fn grows_again(&self, growing: Growing<'context>) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layouts::grown_string(self.context);
        let text = self.builder.build_load(pointer, self.locals[growing.local.0], "")?.into_pointer_value();
        let field = |index: u32| self.builder.build_struct_gep(layout, text, index, "");
        let is_growing = self.is_growing(text)?;
        let (other, forgets, after) = (self.block("other"), self.block("forgets"), self.block("after"));
        self.builder.build_conditional_branch(is_growing, forgets, other)?;
        self.builder.position_at_end(other);
        // Any other text has its end past its last place, so each byte is the runtime's to add.
        let past = integer.const_all_ones().const_to_pointer(pointer);
        let (other_end, other_last) = match growing.short {
            Some(short) => self.grows_short(text, short, past)?,
            None => (past, pointer.const_null()),
        };
        let from = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(forgets);
        self.builder.build_store(field(4)?, integer.const_zero())?;
        let start = self.builder.build_load(pointer, field(2)?, "")?.into_pointer_value();
        let length = self.builder.build_load(integer, field(3)?, "")?.into_int_value();
        let room = self.builder.build_load(integer, field(5)?, "")?.into_int_value();
        let whole = self.builder.build_int_sub(room, integer.const_int(WORD, false), "")?;
        let byte = self.context.i8_type();
        // SAFETY: the text has the room.
        let end = unsafe { self.builder.build_in_bounds_gep(byte, start, &[length], "")? };
        // SAFETY: only an address, which nothing reads or writes where the room is less than a word.
        let last = unsafe { self.builder.build_gep(byte, start, &[whole], "")? };
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let ends = self.builder.build_phi(pointer, "")?;
        ends.add_incoming(&[(&other_end, from), (&end, forgets)]);
        let lasts = self.builder.build_phi(pointer, "")?;
        lasts.add_incoming(&[(&other_last, from), (&last, forgets)]);
        self.builder.build_store(growing.end, ends.as_basic_value())?;
        self.builder.build_store(growing.last, lasts.as_basic_value())?;

        Ok(())
    }

    /// Has a short text go on in the room, and gives its end and the last place for a word there. Any other text has none.
    fn grows_short(
        &self,
        text: PointerValue<'context>,
        short: PointerValue<'context>,
        past: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, PointerValue<'context>), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let place = self.builder.build_struct_gep(layouts::grown_string(self.context), text, 3, "")?;
        let last = self.last_short(short)?;
        let length = self.builder.build_load(integer, place, "")?.into_int_value();
        let is_empty = self.builder.build_int_compare(IntPredicate::EQ, length, integer.const_zero(), "")?;
        let (from, lifts, after) = (self.current()?, self.block("lifts"), self.block("after"));
        self.builder.build_conditional_branch(is_empty, after, lifts)?;
        self.builder.position_at_end(lifts);
        let function = self.letter_function("sharp_text_lift", &[text.into(), short.into()], Some(Type::Text));
        let moved = self.called(function, &[text.into(), short.into()])?.into_pointer_value();
        let has_none = self.builder.build_is_null(moved, "")?;
        let end = self.builder.build_select(has_none, past, moved, "")?.into_pointer_value();
        let lifted_last = self.builder.build_select(has_none, pointer.const_null(), last, "")?.into_pointer_value();
        let lifts = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let ends = self.builder.build_phi(pointer, "")?;
        ends.add_incoming(&[(&short, from), (&end, lifts)]);
        let lasts = self.builder.build_phi(pointer, "")?;
        lasts.add_incoming(&[(&last, from), (&lifted_last, lifts)]);

        Ok((ends.as_basic_value().into_pointer_value(), lasts.as_basic_value().into_pointer_value()))
    }

    /// The last place of the room with a word after it.
    fn last_short(&self, short: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let at = integer.const_int(u64::from(SHORT_WORDS) - 1, false);

        // SAFETY: the room has that many words.
        Ok(unsafe { self.builder.build_in_bounds_gep(integer, short, &[at], "")? })
    }

    /// Has the text say its length again, which only the loop knew.
    pub(super) fn grew(&self, growing: Growing<'context>) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layouts::grown_string(self.context);
        let last = self.builder.build_load(pointer, growing.last, "")?.into_pointer_value();
        let grew = self.builder.build_is_not_null(last, "")?;
        let (says, after) = (self.block("says"), self.block("after"));
        self.builder.build_conditional_branch(grew, says, after)?;
        self.builder.position_at_end(says);
        let slot = self.locals[growing.local.0];
        let text = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        if let Some(short) = growing.short {
            let is_short = self.builder.build_int_compare(IntPredicate::EQ, last, self.last_short(short)?, "")?;
            let (asks, lays, long) = (self.block("asks"), self.block("lays"), self.block("long"));
            self.builder.build_conditional_branch(is_short, asks, long)?;
            self.builder.position_at_end(asks);
            let end = self.builder.build_load(pointer, growing.end, "")?.into_pointer_value();
            let is_empty = self.builder.build_int_compare(IntPredicate::EQ, end, short, "")?;
            self.builder.build_conditional_branch(is_empty, after, lays)?;
            self.builder.position_at_end(lays);
            let passed = [text.into(), short.into(), end.into()];
            let function = self.letter_function("sharp_text_lay", &passed, Some(Type::Text));
            let laid = self.called(function, &passed.map(Into::into))?;
            self.builder.build_store(slot, laid)?;
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(long);
        }
        let field = |index: u32| self.builder.build_struct_gep(layout, text, index, "");
        let start = self.builder.build_load(pointer, field(2)?, "")?.into_pointer_value();
        let end = self.builder.build_load(pointer, growing.end, "")?.into_pointer_value();
        let length = self.builder.build_int_sub(
            self.builder.build_ptr_to_int(end, integer, "")?,
            self.builder.build_ptr_to_int(start, integer, "")?,
            "",
        )?;
        self.builder.build_store(field(3)?, length)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(())
    }

    /// The text of the slot, where a loop only adds to it.
    pub(super) fn growing_in(&self, slot: PointerValue<'context>) -> Option<Growing<'context>> {
        self.growing.iter().find(|growing| self.locals[growing.local.0] == slot).copied()
    }

    /// Writes the bytes of the character at the place, which has room for a word, and gives how many they are.
    fn write_letter(
        &self,
        end: PointerValue<'context>,
        letter: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let bytes = self.builder.build_int_truncate(letter, self.context.i32_type(), "")?;
        let written = self.builder.build_store(end, bytes)?;
        written.set_alignment(1).map_err(|_| Failure::new("LLVM refuses an alignment of 1"))?;
        let length = self.context.i64_type().const_int(LENGTH, false);

        Ok(self.builder.build_right_shift(letter, length, false, "")?)
    }

    /// Adds the character that is one number at the end of the text in the slot, where it lies when it has the room.
    fn append_letter(&mut self, slot: PointerValue<'context>, letter: IntValue<'context>) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let byte = self.context.i8_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let (writes, calls, after) = (self.block("writes"), self.block("calls"), self.block("after"));
        if let Some(growing) = self.growing_in(slot) {
            let end = self.builder.build_load(pointer, growing.end, "")?.into_pointer_value();
            let last = self.builder.build_load(pointer, growing.last, "")?.into_pointer_value();
            let fits = self.builder.build_int_compare(IntPredicate::ULE, end, last, "")?;
            self.expect(fits, writes, calls)?;
            self.builder.position_at_end(writes);
            let more = self.write_letter(end, letter)?;
            // SAFETY: the room goes on for a word past the last byte.
            let end = unsafe { self.builder.build_in_bounds_gep(byte, end, &[more], "")? };
            self.builder.build_store(growing.end, end)?;
        } else {
            let layout = layouts::grown_string(self.context);
            let text = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
            let field = |index: u32| self.builder.build_struct_gep(layout, text, index, "");
            let asks = self.block("asks");
            self.expect(self.is_growing(text)?, asks, calls)?;

            self.builder.position_at_end(asks);
            let length = self.builder.build_load(integer, field(3)?, "")?.into_int_value();
            let room = self.builder.build_load(integer, field(5)?, "")?.into_int_value();
            let left = self.builder.build_int_sub(room, length, "")?;
            let word = integer.const_int(WORD, false);
            let fits = self.builder.build_int_compare(IntPredicate::UGE, left, word, "")?;
            self.expect(fits, writes, calls)?;

            self.builder.position_at_end(writes);
            let start = self.builder.build_load(pointer, field(2)?, "")?.into_pointer_value();
            // SAFETY: the room goes on for a word past the last byte.
            let end = unsafe { self.builder.build_in_bounds_gep(byte, start, &[length], "")? };
            let more = self.write_letter(end, letter)?;
            self.builder.build_store(field(3)?, self.builder.build_int_add(length, more, "")?)?;
            let kept = self.builder.build_load(integer, field(4)?, "")?.into_int_value();
            // An ASCII text stays one with an ASCII character more, whose number is one byte below 128.
            let point = self.builder.build_xor(letter, integer.const_int(1 << LENGTH, false), "")?;
            let short = integer.const_int(0x80, false);
            let is_ascii = self.builder.build_int_compare(IntPredicate::ULT, point, short, "")?;
            let stays = self.builder.build_and(is_ascii, self.is_marked(kept)?, "")?;
            let ascii = integer.const_int(layouts::ASCII, false);
            let kept = self.builder.build_select(stays, ascii, integer.const_zero(), "")?;
            self.builder.build_store(field(4)?, kept)?;
        }
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(calls);
        let moved = self.give_slot(slot)?;
        let function = self.letter_function(APPEND, &[moved.into(), letter.into()], None);
        self.builder.build_call(function, &[moved.into(), letter.into()], "")?;
        self.take_slot(slot, moved)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        Ok(())
    }

    /// Adds the parts at the end of the text of the local, which the slot holds, one after the other, and says whether it
    /// did. Those after the first read nothing the text changes, and throw nothing once a part was added.
    pub(super) fn append_each(
        &mut self,
        slot: PointerValue<'context>,
        parts: &[&'body Expression],
        local: Local,
    ) -> Result<bool, Failure> {
        let Some((first, others)) = parts.split_first() else {
            return Ok(false);
        };
        // Where nothing here catches what is thrown, no code reads the text after that.
        let catches = self.lender.as_ref().is_none_or(super::borrow::Lender::catches);
        let is_apart = |part: &Expression| {
            let mut reads = false;
            each(part, &mut |node| each_named(node, &mut |named| reads |= named == local));

            !reads && (!catches || is_quiet(part))
        };
        if !go_apart(parts) || !(others.is_empty() && is_one(first) || others.iter().all(|part| is_apart(part))) {
            return Ok(false);
        }
        for part in parts {
            if !self.append_one(slot, part, Some(local))? {
                self.append_part(slot, part)?;
            }
        }

        Ok(true)
    }

    /// Adds the part at the end of the text in the slot, where it is one text that is no long one the source writes, and says whether it did. `local` is the one whose slot that is.
    pub(super) fn append_one(
        &mut self,
        slot: PointerValue<'context>,
        part: &'body Expression,
        local: Option<Local>,
    ) -> Result<bool, Failure> {
        if !is_one(part) {
            return Ok(false);
        }
        if let Some(letter) = self::part(part) {
            let letter = self.value(letter)?.into_int_value();
            self.append_letter(slot, letter)?;

            return Ok(true);
        }
        match part {
            Expression::At(site, part) => {
                let outer = self.site.replace(site);
                let done = self.append_one(slot, part, local);
                self.site = outer;
                done?;
            }
            Expression::Then(first, second) => {
                self.evaluate(first)?;
                self.append_one(slot, second, local)?;
            }
            Expression::Conditional(condition, then, otherwise) => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                for (block, part) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    if !self.append_one(slot, part, local)? {
                        self.append_part(slot, part)?;
                    }
                    self.builder.build_unconditional_branch(after)?;
                }
                self.builder.position_at_end(after);
            }
            Expression::Join(parts) => {
                let mut flat = Vec::new();
                super::flatten(parts, &mut flat);
                let is_added = match local {
                    Some(local) => self.append_each(slot, &flat, local)?,
                    None => false,
                };
                if !is_added {
                    self.append_together(slot, &flat)?;
                }
            }
            Expression::Runtime(REPEAT, _, values) => {
                let given = values.iter().map(|value| self.value(value)).collect::<Result<Vec<_>, _>>()?;
                let moved = self.give_slot(slot)?;
                let passed = [moved.into(), given[0], given[1]];
                let function = self.letter_function(APPEND_TIMES, &passed, None);
                self.builder.build_call(function, &passed.map(Into::into), "")?;
                self.take_slot(slot, moved)?;
            }
            Expression::Text(text) => {
                let letter = number(text).unwrap_or_default().cast_unsigned();
                let letter = self.context.i64_type().const_int(letter, false);
                self.append_letter(slot, letter)?;
            }
            Expression::Call(function, given) if self.cuts(*function, given) => {
                self.append_cut(slot, part, given)?;
            }
            Expression::IntToText(number) => {
                let number = self.value(number)?;
                let written = self.write_at_end(slot, WRITE_NUMBER, &[number])?;
                let moved = self.give_slot(slot)?;
                let passed = [moved.into(), number];
                let function = self.letter_function(APPEND_NUMBER, &passed, None);
                self.builder.build_call(function, &passed.map(Into::into), "")?;
                self.take_slot(slot, moved)?;
                self.goes_on_at(written)?;
            }
            _ => self.append_part(slot, part)?,
        }

        Ok(true)
    }

    /// Whether the call only gives a part of a text, and its arguments can be worked out twice.
    fn cuts(&self, function: FunctionId, given: &[Expression]) -> bool {
        let (Some(function), [text, start, end]) = (self.program.get(function.0), given) else {
            return false;
        };
        let is_known = match without_site(end) {
            Expression::Some(end) => is_quiet(end),
            Expression::Null(_) => true,
            _ => false,
        };

        is_known && reads_again(text) && is_quiet(start) && is_substring(function)
    }

    /// Adds a part of a text with no text made of it. Where the runtime leaves that, the call gives the part, or throws.
    fn append_cut(
        &mut self,
        slot: PointerValue<'context>,
        part: &'body Expression,
        given: &'body [Expression],
    ) -> Result<(), Failure> {
        let [text, start, end] = given else {
            return Err(Failure::new("a part of a text with other than two places"));
        };
        let (text, lent) = self.lend_beside(text, &[start, end], false)?;
        let start = self.value(start)?;
        let (stop, ends) = match without_site(end) {
            Expression::Some(end) => (self.value(end)?, true),
            _ => (self.context.i64_type().const_zero().into(), false),
        };
        let ends = self.context.bool_type().const_int(ends.into(), false);
        let written = self.write_at_end(slot, WRITE_CUT, &[text, start, stop, ends.into()])?;
        let moved = self.give_slot(slot)?;
        let passed = [moved.into(), text, start, stop, ends.into()];
        let function = self.letter_function(APPEND_CUT, &passed, Some(Type::Bool));
        let done = self.called(function, &passed.map(Into::into))?.into_int_value();
        self.take_slot(slot, moved)?;
        let (asks, after) = (self.block("asks"), self.block("after"));
        self.expect(done, after, asks)?;
        self.builder.position_at_end(asks);
        self.append_part(slot, part)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.goes_on_at(written)?;

        self.let_go(text, lent)
    }

    /// Has the runtime write bytes where the text of the slot ends, which a loop knows. Code goes on where it can't, and
    /// gives the block for after it did, which [`Self::goes_on_at`] takes.
    pub(super) fn write_at_end(
        &self,
        slot: PointerValue<'context>,
        symbol: &str,
        values: &[BasicValueEnum<'context>],
    ) -> Result<Option<BasicBlock<'context>>, Failure> {
        let Some(growing) = self.growing_in(slot) else {
            return Ok(None);
        };
        let pointer = self.context.ptr_type(AddressSpace::default());
        let end = self.builder.build_load(pointer, growing.end, "")?;
        let last = self.builder.build_load(pointer, growing.last, "")?;
        let (writes, wrote) = (self.block("writes"), self.block("wrote"));
        let (calls, after) = (self.block("calls"), self.block("after"));
        let (from, past) = (end.into_pointer_value(), last.into_pointer_value());
        let fits = self.builder.build_int_compare(IntPredicate::ULE, from, past, "")?;
        self.expect(fits, writes, calls)?;
        self.builder.position_at_end(writes);
        let passed: Vec<_> = [end, last].into_iter().chain(values.iter().copied()).collect();
        let function = self.letter_function(symbol, &passed, Some(Type::Text));
        let passed: Vec<_> = passed.into_iter().map(Into::into).collect();
        let next = self.called(function, &passed)?.into_pointer_value();
        let is_written = self.builder.build_is_not_null(next, "")?;
        self.expect(is_written, wrote, calls)?;
        self.builder.position_at_end(wrote);
        self.builder.build_store(growing.end, next)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(calls);

        Ok(Some(after))
    }

    pub(super) fn goes_on_at(&self, after: Option<BasicBlock<'context>>) -> Result<(), Failure> {
        if let Some(after) = after {
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
        }

        Ok(())
    }

    /// As [`Self::lend_beside`], for an operator that only reads the bytes of a text while it runs, and keeps it nowhere.
    /// A part of a text whose places can be worked out twice is then none of its own: it lies in room of this
    /// function's, and its bytes where they are.
    pub(super) fn read_beside(
        &mut self,
        text: &'body Expression,
        after: &[&'body Expression],
    ) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        let given = match without_site(text) {
            Expression::Call(function, given) if self.cuts(*function, given) => given,
            _ => return self.lend_beside(text, after, false),
        };
        let [of, start, end] = given.as_slice() else {
            return self.lend_beside(text, after, false);
        };
        let beside: Vec<&Expression> = [start, end].into_iter().chain(after.iter().copied()).collect();
        if !self.lender.as_ref().is_some_and(|lender| lender.lends_beside(of, &beside, false)) {
            return self.lend_beside(text, after, false);
        }
        // The release of the one in the room does nothing.
        Ok((self.lay(text, [of, start, end])?, false))
    }

    /// The `int` with what it is padded with in the function's own room, for code that only reads its bytes. None for any
    /// other part.
    pub(super) fn padded_to_read(
        &mut self,
        part: &'body Expression,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let Expression::Runtime(written::PADDED, _, given) = without_site(part) else {
            return Ok(None);
        };
        let given = given.iter().map(|given| self.value(given)).collect::<Result<Vec<_>, _>>()?;
        let room = self.room(self.context.i64_type().array_type(CUT_WORDS).into())?;
        let mut passed = vec![room.into()];
        passed.extend(&given);
        let function = self.letter_function(PADDED_CUT, &passed, Some(Type::Bool));
        let passed: Vec<BasicMetadataValueEnum<'context>> = passed.into_iter().map(Into::into).collect();
        let fits = self.called(function, &passed)?.into_int_value();
        let (from, longer, after) = (self.current()?, self.block("longer"), self.block("after"));
        self.expect(fits, after, longer)?;
        self.builder.position_at_end(longer);
        let function = self.letter_function(written::PADDED, &given, Some(Type::Text));
        let given: Vec<BasicMetadataValueEnum<'context>> = given.into_iter().map(Into::into).collect();
        let made = self.called(function, &given)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let read = self.builder.build_phi(self.context.ptr_type(AddressSpace::default()), "")?;
        read.add_incoming(&[(&room, from), (&made, longer)]);

        Ok(Some(read.as_basic_value()))
    }

    /// The part of a text that a local holds for code that only reads its bytes.
    pub(super) fn part_to_read(&mut self, part: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        if let Expression::At(site, part) = part {
            let outer = self.site.replace(site);
            let value = self.part_to_read(part);
            self.site = outer;

            return value;
        }
        if let Expression::Mutate(symbol, place, given, _) = part
            && let Some((_, cuts)) = parts::NEXT.iter().find(|(next, _)| next == symbol)
            && let Some((_, given)) = given.split_last()
        {
            let (_, slot) = self.place(place, &[])?;
            let room = self.room(self.context.i64_type().array_type(CUT_WORDS).into())?;
            let mut passed: Vec<BasicValueEnum<'context>> = vec![room.into(), slot.into()];
            for given in given {
                passed.push(self.borrowed(given)?);
            }
            let function = self.letter_function(cuts, &passed, None);
            let passed: Vec<BasicMetadataValueEnum<'context>> = passed.into_iter().map(Into::into).collect();
            self.builder.build_call(function, &passed, "")?;

            return Ok(room.into());
        }

        let (value, lent) = self.read_beside(part, &[])?;
        if lent {
            self.retain(value)?;
        }

        Ok(value)
    }

    /// The part of a text as one in the function's own room, or a text of its own where the runtime can't lay it there.
    fn lay(
        &mut self,
        text: &'body Expression,
        [of, start, end]: [&'body Expression; 3],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let of = self.borrowed(of)?;
        let near = near_start(start, end);
        let start = self.value(start)?;
        let (stop, ends) = match without_site(end) {
            Expression::Some(end) => (self.value(end)?, true),
            _ => (self.context.i64_type().const_zero().into(), false),
        };
        let ends = self.context.bool_type().const_int(ends.into(), false);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let room = self.room(self.context.i64_type().array_type(CUT_WORDS).into())?;
        let (asks, after) = (self.block("asks"), self.block("after"));
        let laid = match near {
            Some(places) => Some(self.lay_near(room, of.into_pointer_value(), places)?),
            None => None,
        };
        let passed = [room.into(), of, start, stop, ends.into()];
        let function = self.letter_function(CUT, &passed, Some(Type::Bool));
        let done = self.called(function, &passed.map(Into::into))?.into_int_value();
        let from = self.current()?;
        self.expect(done, after, asks)?;
        self.builder.position_at_end(asks);
        let made = self.value(text)?;
        let last = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        if let Some(laid) = laid {
            self.builder.position_at_end(laid);
            self.builder.build_unconditional_branch(after)?;
        }
        self.builder.position_at_end(after);
        let read = self.builder.build_phi(pointer, "")?;
        read.add_incoming(&[(&room, from), (&made, last)]);
        if let Some(laid) = laid {
            read.add_incoming(&[(&room, laid)]);
        }

        Ok(read.as_basic_value())
    }

    /// Lays a part of the first word of a text whose bytes stand beside it, where those up to the end of the part are
    /// ASCII. Gives the block for after that, and goes on in one for any other text.
    fn lay_near(
        &self,
        room: PointerValue<'context>,
        of: PointerValue<'context>,
        (start, stop): (u64, u64),
    ) -> Result<BasicBlock<'context>, Failure> {
        let integer = self.context.i64_type();
        let number = |number: u64| integer.const_int(number, false);
        let (reads, lays, calls) = (self.block("reads"), self.block("lays"), self.block("calls"));
        let [bytes, length] = self.held_text(of)?;
        let table = super::measured::inline_text(self.context, self.module).as_pointer_value();
        let is_beside = self.builder.build_int_compare(IntPredicate::EQ, self.table_of(of)?, table, "")?;
        let has = self.builder.build_int_compare(IntPredicate::UGE, length.into_int_value(), number(stop), "")?;
        self.expect(self.builder.build_and(is_beside, has, "")?, reads, calls)?;
        self.builder.position_at_end(reads);
        let word = self.builder.build_load(integer, bytes.into_pointer_value(), "")?.into_int_value();
        let ends = u64::MAX >> (8 * (WORD - stop));
        let high = self.builder.build_and(word, number(ends & super::measured::HIGH), "")?;
        let is_ascii = self.builder.build_int_compare(IntPredicate::EQ, high, number(0), "")?;
        self.expect(is_ascii, lays, calls)?;
        self.builder.position_at_end(lays);
        let head = self.builder.build_and(word, number(ends), "")?;
        let part = self.builder.build_right_shift(head, number(8 * start), false, "")?;
        self.start_object(room, table)?;
        self.builder.build_store(room, self.context.i32_type().const_int(layouts::IN_ROOM, false))?;
        // SAFETY: the room has five words, of which a text's object takes three.
        let place = |at: u64| unsafe { self.builder.build_in_bounds_gep(integer, room, &[number(at)], "") };
        self.builder.build_store(place(1)?, place(3)?)?;
        self.builder.build_store(place(2)?, number(stop - start))?;
        self.builder.build_store(place(3)?, part)?;
        self.builder.build_store(place(4)?, number(0))?;
        self.builder.position_at_end(calls);

        Ok(lays)
    }

    /// Adds the text that the part gives at the end of the text in the slot, one of a single byte as a character.
    fn append_part(&mut self, slot: PointerValue<'context>, part: &'body Expression) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let (added, lent) = self.lend_beside(part, &[], false)?;
        let [start, length] = self.held_text(added.into_pointer_value())?;
        let one = integer.const_int(1, false);
        let short = self.builder.build_int_compare(IntPredicate::EQ, length.into_int_value(), one, "")?;
        let (single, longer, after) = (self.block("single"), self.block("longer"), self.block("after"));
        self.builder.build_conditional_branch(short, single, longer)?;

        self.builder.position_at_end(single);
        let byte = self.builder.build_load(self.context.i8_type(), start.into_pointer_value(), "")?;
        let byte = self.builder.build_int_z_extend(byte.into_int_value(), integer, "")?;
        let letter = self.builder.build_or(byte, integer.const_int(1 << LENGTH, false), "")?;
        self.append_letter(slot, letter)?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(longer);
        self.append_text_at(slot, added)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);

        self.let_go(added, lent)
    }

    pub(super) fn letter_function(
        &self,
        symbol: &str,
        values: &[BasicValueEnum<'context>],
        returns: Option<Type>,
    ) -> FunctionValue<'context> {
        self.module.get_function(symbol).unwrap_or_else(|| {
            let takes: Vec<_> = values.iter().map(|value| value.get_type().into()).collect();
            let signature = match returns {
                Some(returns) => value_type(self.context, returns).fn_type(&takes, false),
                None => self.context.void_type().fn_type(&takes, false),
            };

            self.module.add_function(symbol, signature, None)
        })
    }
}
