//! Holds an `int` that is always small in fewer bytes, where it lies in memory.
//!
//! [`crate::ranges`] knows the numbers that each field and each `List` can hold. Where 1 or 4 bytes take all of them, the
//! field or the element takes as many, so more of them lie in one line of the processor's cache. Code that reads one has
//! it as an `int` again at once.

use mago_hash::HashMap;

use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Flat;
use crate::mir::Function;
use crate::mir::Pack;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Width;
use crate::range::Range;
use crate::walk::Child;
use crate::walk::children;
use crate::walk::parts;

/// The runtime's functions on a list of `int`s, and those for one of bytes and of halves.
const NARROWED: [(&str, [&str; 2]); 11] = [
    ("sharp_list_slice_words", ["sharp_list_slice_small", "sharp_list_slice_halves"]),
    ("sharp_list_reversed_words", ["sharp_list_reversed_small", "sharp_list_reversed_halves"]),
    ("sharp_list_clear_words", ["sharp_list_clear_small", "sharp_list_clear_halves"]),
    ("sharp_list_remove_at_words", ["sharp_list_remove_at_small", "sharp_list_remove_at_halves"]),
    ("sharp_list_insert_words", ["sharp_list_insert_small", "sharp_list_insert_halves"]),
    ("sharp_list_set_words", ["sharp_list_set_small", "sharp_list_set_halves"]),
    ("sharp_list_extend_words", ["sharp_list_extend_small", "sharp_list_extend_halves"]),
    ("sharp_byte_values", ["sharp_byte_values_small", "sharp_byte_values_halves"]),
    // No list of code points is one of bytes, as a character can be past the first 256.
    ("sharp_code_points", ["sharp_code_points", "sharp_code_points_halves"]),
    ("sharp_pack_ints", ["sharp_pack_ints_small", "sharp_pack_ints_halves"]),
    ("sharp_list_join_words", ["sharp_list_join_small", "sharp_list_join_halves"]),
];

/// The runtime's function that does the same on lists of the width, where it has one.
pub(crate) fn narrowed(symbol: &str, width: Width) -> Option<&'static str> {
    let (_, [small, halves]) = NARROWED.iter().find(|(of_words, _)| *of_words == symbol)?;

    Some(match width {
        Width::Byte => small,
        Width::Half => halves,
    })
}

/// Whether the runtime has the function for lists of each width.
pub(crate) fn is_narrowed(symbol: &str) -> bool {
    NARROWED.iter().any(|(of_words, _)| *of_words == symbol)
}

/// The fewest bytes that hold each of the numbers, where that is fewer than an `int` takes.
pub(crate) fn width_of(range: Range) -> Option<Width> {
    let within = |least: i64, most: i64| range.least >= least && range.most <= most;
    if range.is_none() {
        None
    } else if within(0, u8::MAX.into()) {
        Some(Width::Byte)
    } else {
        within(i32::MIN.into(), i32::MAX.into()).then_some(Width::Half)
    }
}

/// Has the value be held in the width.
pub(crate) fn shorten(value: &mut Expression, width: Width) {
    let held = std::mem::replace(value, Expression::Int(0));
    *value = Expression::Small(width, Box::new(held));
}

/// Has the expression, which gives an `int` of the width, give an `int`.
pub(crate) fn lengthen(expression: &mut Expression, width: Width) {
    let held = std::mem::replace(expression, Expression::Int(0));
    *expression = Expression::Whole(width, Box::new(held));
}

/// Has every type that names the fields of a class say how the class holds each now.
pub(crate) fn retype(classes: &mut [Class], functions: &mut [Function]) {
    let mut retyper =
        Retyper { fields: classes.iter().map(|class| class.fields.clone()).collect(), made: HashMap::default() };
    for class in classes {
        class.fields.iter_mut().for_each(|kind| retyper.kind(kind));
    }
    for function in functions {
        function.locals.iter_mut().chain(&mut function.returns).for_each(|kind| retyper.kind(kind));
        for statement in &mut function.body {
            retyper.statement(statement);
        }
    }
}

struct Retyper {
    /// The type of each field of each class.
    fields: Vec<Vec<Type>>,
    made: HashMap<Flat, Flat>,
}

impl Retyper {
    fn flat(&mut self, flat: &mut Flat) {
        if let Some(made) = self.made.get(flat) {
            *flat = *made;
            return;
        }
        let mut fields = flat.fields.to_vec();
        for (index, kind) in fields.iter_mut().enumerate() {
            let own = self.fields[flat.class].get(index).copied();
            if let (Type::Int | Type::Text | Type::List(Element::Word), Some(own)) = (&kind, own) {
                *kind = own;
            }
            self.kind(kind);
        }
        let made = if fields == flat.fields { *flat } else { Flat { fields: Vec::leak(fields), ..*flat } };
        self.made.insert(*flat, made);
        *flat = made;
    }

    fn kind(&mut self, kind: &mut Type) {
        match kind {
            Type::Struct(flat) => self.flat(flat),
            Type::List(element) | Type::Table { values: element, .. } => self.element(element),
            Type::Packed(pack) => self.pack(pack),
            _ => {}
        }
    }

    fn element(&mut self, element: &mut Element) {
        if let Element::Flat(flat) = element {
            self.flat(flat);
        }
    }

    fn pack(&mut self, pack: &mut Pack) {
        let mut key = *pack.key;
        self.kind(&mut key);
        if key != *pack.key {
            pack.key = Box::leak(Box::new(key));
        }
        if let Some(value) = &mut pack.value {
            self.element(value);
        }
    }

    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => self.expression(expression),
            Child::Place(place) => crate::walk::each_child(Child::Place(place), &mut |held| self.expression(held)),
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => statements.iter_mut().for_each(|statement| self.statement(statement)),
        }
    }

    fn statement(&mut self, statement: &mut Statement) {
        if let Statement::Clear(_, Some(pack)) = statement {
            self.pack(pack);
        }
        parts(statement, &mut |child| self.child(child));
    }

    fn expression(&mut self, expression: &mut Expression) {
        children(expression, &mut |child| self.child(child));
        match expression {
            Expression::Value(flat, ..) | Expression::Fields(flat, ..) => self.flat(flat),
            Expression::Invoke(_, Some(kind), _)
            | Expression::Binary(_, kind, ..)
            | Expression::Runtime(_, kind, _)
            | Expression::Given(_, kind, _)
            | Expression::Mutate(_, _, _, Some(kind))
            | Expression::Throw(_, kind)
            | Expression::Leave(_, kind)
            | Expression::Await(_, Some(kind))
            | Expression::Taken(_, Some(kind))
            | Expression::Current(_, kind)
            | Expression::Boxed(kind, _)
            | Expression::Sorted(_, kind, ..)
            | Expression::Index(_, _, kind)
            | Expression::Find(_, _, kind)
            | Expression::Null(kind)
            | Expression::IsKind(kind, _)
            | Expression::Unboxed(kind, _)
            | Expression::Has(_, _, kind)
            | Expression::Put(_, _, _, kind)
            | Expression::Remove(_, _, kind)
            | Expression::Cast(kind, _) => self.kind(kind),
            Expression::Lookup(_, _, key, value) => {
                self.kind(key);
                self.kind(value);
            }
            Expression::Take(_, _, key, value) => {
                if let Some(key) = key {
                    self.kind(key);
                }
                self.kind(value);
            }
            Expression::EntryKey(_, _, kind, pack)
            | Expression::EntryValue(_, _, kind, pack)
            | Expression::Keys(_, kind, pack)
            | Expression::Values(_, kind, pack) => {
                self.kind(kind);
                if let Some(pack) = pack {
                    self.pack(pack);
                }
            }
            Expression::IsGone(_, _, Some(pack)) => self.pack(pack),
            Expression::Table { key, values, .. } => {
                self.kind(key);
                self.element(values);
            }
            Expression::List(element, _) | Expression::ListJoin(element, ..) => self.element(element),
            _ => {}
        }
    }
}
