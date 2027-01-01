//! Two locals of a loop that never name one object, such as the two bodies of `for (j = i + 1; …)` in a simulation.
//!
//! Two objects of a class can be one, so LLVM reads the fields of the first again after each write to the second. Where
//! the list never holds an object twice, as [`crate::ranges`] finds, and the two places in it are never the same, LLVM
//! hears that a write to one leaves the other as it was, and keeps its fields in registers over the whole loop.

use inkwell::intrinsics::Intrinsic;
use inkwell::values::InstructionOpcode;
use inkwell::values::InstructionValue;
use inkwell::values::MetadataValue;

use super::Failure;
use super::Writer;
use super::alone::is_quiet;
use super::borrow::changed_by;
use super::kept::bare;
use super::kept::is_same;
use super::kept::root;
use super::kept::stays;
use super::memory::own_scope;
use super::steady::Kills;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Statement;
use crate::mir::Type;
use crate::ranges::Ranges;
use crate::walk::each_in;

/// The locals that hold the one object, and those that hold the other.
type Pair = [Vec<Local>; 2];

/// A pair around the code that is written, and what LLVM calls the memory of each.
pub(super) struct Apart<'context> {
    locals: Pair,
    scopes: [MetadataValue<'context>; 2],
}

/// What the local is given, where the function gives it a value once.
fn given_once(function: &Function, local: Local) -> bool {
    let mut times = 0;
    each_in(&function.body, &mut |node| changed_by(node, &mut |changed| times += usize::from(changed == local)));

    times == 1 && local.0 >= function.parameters
}

/// The local, the list and the place in it of `local = list[place]`.
fn read_from(statement: &Statement) -> Option<(Local, &Expression, Local, &Expression)> {
    let Statement::Set(local, value) = statement else {
        return None;
    };
    let read = bare(value);
    let Expression::Index(list, place, Type::Object) = read else {
        return None;
    };
    let Expression::Local(place) = bare(place) else {
        return None;
    };

    Some((*local, list, *place, read))
}

/// Whether the statements that end a turn only have the place go on.
fn counts_up(step: &[Statement], place: Local) -> bool {
    let [Statement::Evaluate(step) | Statement::Set(_, step)] = step else {
        return false;
    };
    let more = |value: &Expression| {
        matches!(bare(value), Expression::Binary(Binary::Add, _, one, by)
            if *bare(one) == Expression::Local(place) && matches!(bare(by), Expression::Int(1..)))
    };

    matches!(bare(step), Expression::Assign(local, value) if *local == place && more(value))
}

/// The locals of the function that are only ever given what the local holds, and the local.
fn same_as(function: &Function, local: Local) -> Vec<Local> {
    let mut given = Vec::new();
    each_in(&function.body, &mut |node| {
        if let crate::walk::Node::Expression(Expression::Assign(to, value)) = node
            && *bare(value) == Expression::Local(local)
        {
            given.push(*to);
        }
    });
    given.retain(|given| given_once(function, *given));
    given.push(local);

    given
}

/// The two objects that each turn of the loop, the last of the statements, reads from two places of one list.
fn pair(function: &Function, statements: &[Statement], ranges: &Ranges, kills: &Kills) -> Option<Pair> {
    let (Statement::Loop { condition, body, step, test_first: true }, before) = statements.split_last()? else {
        return None;
    };
    let (Statement::Set(place, start), before) = before.split_last()? else {
        return None;
    };
    let Expression::Binary(Binary::Add, _, first, by) = bare(start) else {
        return None;
    };
    let (Expression::Local(first), Expression::Int(1..)) = (bare(first), bare(by)) else {
        return None;
    };
    let (mut found, mut between) = (None, Vec::new());
    for statement in before.iter().rev() {
        found = read_from(statement).filter(|(_, _, at, _)| at == first);
        // What stands between the two reads leaves the list and both places as they are.
        if found.is_some() || !matches!(statement, Statement::Set(_, value) if is_quiet(value)) {
            break;
        }
        between.push(statement);
    }
    let (one, list, _, read) = found?;
    let (other, same, _, again) =
        body.iter().find_map(|statement| read_from(statement).filter(|(_, _, at, _)| at == place))?;
    let leaves = |statement: &&Statement| {
        let of = root(list, &mut Vec::new());
        matches!(statement, Statement::Set(local, _) if local != first && Some(*local) != of)
    };
    let mut is_changed = false;
    each_in(body, &mut |node| changed_by(node, &mut |changed| is_changed |= changed == *place || changed == *first));
    let holds = !is_changed
        && between.iter().all(leaves)
        && counts_up(step, *place)
        && is_same(list, same)
        && ranges.is_of_others(read)
        && ranges.is_of_others(again)
        && [one, other].iter().all(|local| given_once(function, *local))
        && stays(list, condition, body, step, kills);

    holds.then(|| [same_as(function, one), same_as(function, other)])
}

impl<'context> Writer<'context, '_, '_> {
    /// Says from here on that the two objects of a loop which the last of the statements is are not one, where they are not.
    pub(super) fn part_pair(&mut self, statements: &[Statement]) -> Result<bool, Failure> {
        let found = self.body.and_then(|function| pair(function, statements, self.ranges, self.kills));
        let Some(locals) = found else {
            return Ok(false);
        };
        let context = self.context;
        self.pairs += 1;
        let name = |part: &str| format!("{} {} {part}", self.function.get_name().to_string_lossy(), self.pairs);
        let domain = context.metadata_node(&[context.metadata_string(&name("pair")).into()]);
        let scopes = ["one", "other"]
            .map(|part| context.metadata_node(&[context.metadata_string(&name(part)).into(), domain.into()]));
        // A turn of the loop around this one has a pair of its own.
        let declared = Intrinsic::find("llvm.experimental.noalias.scope.decl")
            .and_then(|found| found.get_declaration(self.module, &[]))
            .ok_or(Failure::new("LLVM has no scopes"))?;
        for scope in scopes {
            self.builder.build_call(declared, &[context.metadata_node(&[scope.into()]).into()], "")?;
        }
        self.apart.push(Apart { locals, scopes });

        Ok(true)
    }

    /// Says of the load or the store of a field of the object which of a pair around it is written or read.
    pub(super) fn of_pair(
        &self,
        object: &Expression,
        access: Option<InstructionValue<'context>>,
    ) -> Result<(), Failure> {
        let (Expression::Local(local) | Expression::Assign(local, _)) = bare(object) else {
            return Ok(());
        };
        let access =
            access.filter(|access| matches!(access.get_opcode(), InstructionOpcode::Load | InstructionOpcode::Store));
        let Some(access) = access else {
            return Ok(());
        };
        let context = self.context;
        let mut scopes = Vec::new();
        if access.get_opcode() == InstructionOpcode::Load {
            scopes.push(own_scope(context).into());
        }
        let mut others = Vec::new();
        for Apart { locals, scopes: [one, other] } in &self.apart {
            let (own, left) = match locals {
                [ones, _] if ones.contains(local) => (one, other),
                [_, others] if others.contains(local) => (other, one),
                _ => continue,
            };
            scopes.push((*own).into());
            others.push((*left).into());
        }
        if others.is_empty() {
            return Ok(());
        }
        for (kind, scopes) in [("alias.scope", scopes), ("noalias", others)] {
            access
                .set_metadata(context.metadata_node(&scopes), context.get_kind_id(kind))
                .map_err(|_| Failure::new("an access takes no metadata"))?;
        }

        Ok(())
    }
}
