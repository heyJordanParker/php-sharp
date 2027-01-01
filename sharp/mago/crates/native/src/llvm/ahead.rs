//! Asks for the memory of the values a loop reads later, where each turn does much with one.
//!
//! `items.groupBy((item) => item.kind)` reads each object of a list and then a text of it, from wherever they are. The
//! processor looks far enough ahead to fetch those of the next turns beside each other in a small loop, and not in one
//! that looks a text up in a table in each turn. So the loop asks for the object and the text of a later turn itself,
//! where the objects of a long list lie far from each other, as those of a sorted one do.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::intrinsics::Intrinsic;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::borrow::Node;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// Takes the list, the place in it, and the class and the place of the field that holds the text.
pub(super) const AHEAD: &str = "sharp_list_ahead";

/// Whether the objects of a list are many and lie far from each other.
const IS_SPREAD: &str = "sharp_list_is_spread";

/// How many turns ahead a loop asks for an object, and for its text, which the object has to be there for.
const OBJECT: u64 = 16;
const TEXT: u64 = 8;

pub(super) fn with_ahead(mut program: Program) -> Program {
    for function in &mut program.functions {
        let Function { locals, body, .. } = function;
        in_statements(body, locals);
    }

    program
}

fn in_statements(statements: &mut Vec<Statement>, kinds: &mut Vec<Type>) {
    for mut statement in std::mem::take(statements) {
        match &mut statement {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, kinds);
                in_statements(otherwise, kinds);
            }
            Statement::Loop { condition, body, step, .. } => {
                in_statements(body, kinds);
                if let Some((list, at)) = walked(condition, step)
                    && let Some((after, asks)) = asked(body, (list, at), kinds)
                {
                    kinds.push(Type::Bool);
                    let is_spread = Local(kinds.len() - 1);
                    let told = Expression::Runtime(IS_SPREAD, Type::Bool, vec![Expression::Local(list)]);
                    statements.push(Statement::Set(is_spread, told));
                    let condition = Expression::Local(is_spread);
                    body.insert(after, Statement::If { condition, then: vec![asks], otherwise: Vec::new() });
                }
            }
            Statement::Try { body, .. } | Statement::ForEach { body, .. } => in_statements(body, kinds),
            _ => {}
        }
        statements.push(statement);
    }
}

/// The list whose every element the loop reads, and the local that counts them.
fn walked(condition: &Expression, step: &[Statement]) -> Option<(Local, Local)> {
    let Expression::Binary(Binary::Less, Type::Int, at, count) = without_site(condition) else {
        return None;
    };
    let (Expression::Local(at), Expression::Count(list)) = (without_site(at), without_site(count)) else {
        return None;
    };
    let Expression::Local(list) = without_site(list) else {
        return None;
    };
    let [Statement::Set(stepped, next)] = step else {
        return None;
    };
    let Expression::Binary(Binary::Add, Type::Int, one, by) = without_site(next) else {
        return None;
    };
    let counts = stepped == at && *without_site(one) == Expression::Local(*at) && **by == Expression::Int(1);

    counts.then_some((*list, *at))
}

/// What asks for the object of a later turn and its text, where the body looks the text of this turn's object up, and
/// where in the body it goes: the place is one the list has once the object of this turn is read.
fn asked(body: &[Statement], (list, at): (Local, Local), kinds: &[Type]) -> Option<(usize, Statement)> {
    let reads = |statement: &Statement| match statement {
        Statement::Set(object, value) => match without_site(value) {
            Expression::Index(from, index, Type::Object)
                if *without_site(from) == Expression::Local(list) && *without_site(index) == Expression::Local(at) =>
            {
                Some(*object)
            }
            _ => None,
        },
        _ => None,
    };
    let (before, object) = body.iter().enumerate().find_map(|(at, statement)| Some((at, reads(statement)?)))?;
    let (mut read, mut looks, mut stays) = (None, false, true);
    for statement in body {
        each_statement(statement, &mut |node| {
            each_written(node, &mut |local| stays &= local != list && local != at);
            match node {
                Node::Statement(Statement::Set(local, value)) => match without_site(value) {
                    Expression::Field(of, class, field)
                        if kinds[local.0] == Type::Text && *without_site(of) == Expression::Local(object) =>
                    {
                        read = Some((*local, *class, *field));
                    }
                    _ => {}
                },
                Node::Expression(Expression::Mutate(symbol, place, given, _))
                    if symbol.starts_with("sharp_table_group_text_") && matches!(**place, Place::Local(_)) =>
                {
                    looks |= given.first().is_some_and(|key| {
                        read.is_some_and(|(text, ..)| *without_site(key) == Expression::Local(text))
                    });
                }
                _ => {}
            }
        });
    }
    let (_, ClassId(class), field) = read.filter(|_| looks && stays)?;
    let places = [class, field].map(|place| Expression::Int(place.cast_signed() as i64));
    let given = [list, at].map(Expression::Local).into_iter().chain(places).collect();

    Some((before + 1, Statement::Evaluate(Expression::Runtime(AHEAD, Type::Int, given))))
}

impl<'context, 'body> Writer<'_, 'context, 'body> {
    /// Asks for an object that the list holds later and for the text of a nearer one.
    pub(super) fn ask_ahead(&mut self, given: &'body [Expression]) -> Result<(), Failure> {
        let [list, at, Expression::Int(class), Expression::Int(field)] = given else {
            return Err(Failure::new("a loop asks ahead for no field of a list"));
        };
        let place = |place: i64| usize::try_from(place).map_err(|_| Failure::new("a class has no such place"));
        let (class, field) = (ClassId(place(*class)?), place(*field)?);
        let list = self.borrowed(list)?.into_pointer_value();
        let at = self.value(at)?.into_int_value();
        let (start, length) = self.elements(list)?;
        let (integer, pointer) = (self.context.i64_type(), self.context.ptr_type(AddressSpace::default()));
        let later = self.builder.build_int_add(at, integer.const_int(OBJECT, false), "")?;
        let is_there = self.builder.build_int_compare(IntPredicate::ULT, later, length, "")?;
        let (asks, goes_on) = (self.block("asks"), self.block("goes_on"));
        self.builder.build_conditional_branch(is_there, asks, goes_on)?;
        self.builder.position_at_end(asks);
        let nearer = self.builder.build_int_add(at, integer.const_int(TEXT, false), "")?;
        let [later, nearer] = [later, nearer].map(|at| {
            // SAFETY: the list has an element at both, as the later one is below its length.
            let slot = unsafe { self.builder.build_in_bounds_gep(pointer, start, &[at], "")? };

            Ok::<_, Failure>(self.builder.build_load(pointer, slot, "")?.into_pointer_value())
        });
        self.ask_for(later?)?;
        let slot = self.slot(nearer?, class, field)?;
        self.ask_for(self.builder.build_load(pointer, slot, "")?.into_pointer_value())?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    fn ask_for(&self, place: PointerValue<'context>) -> Result<(), Failure> {
        let asks = Intrinsic::find("llvm.prefetch")
            .and_then(|found| found.get_declaration(self.module, &[place.get_type().into()]))
            .ok_or(Failure::new("LLVM asks for no memory ahead"))?;
        let [reads, stays, is_data] = [0, 3, 1].map(|told| self.context.i32_type().const_int(told, false));
        self.builder.build_call(asks, &[place.into(), reads.into(), stays.into(), is_data.into()], "")?;

        Ok(())
    }
}
