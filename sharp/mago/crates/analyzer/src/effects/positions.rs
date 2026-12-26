//! Where each file's effect summaries hold a position, so an edit that only moves lines moves a solve's positions in
//! place of solving again.
//!
//! A position is an offset, a line, or a lambda's name, which holds its line and column. [`shape`] writes each as its
//! rank among its file's, so two files whose summaries differ in positions alone have one shape. [`Moves`] pairs the
//! positions of two such files, which [`Effects::move_to`] then moves a solve by.

use std::collections::BTreeSet;
use std::sync::Arc;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_span::Span;
use mago_word::Word;
use mago_word::word;

use super::AfterRoutes;
use super::Body;
use super::Changed;
use super::EffectSummary;
use super::Effects;
use super::FixedCall;
use super::FunctionValue;
use super::Item;
use super::Parallel;
use super::Report;
use super::Roots;
use super::Runs;
use super::Transaction;

/// What [`EffectSummary::walk`] and [`Effects::move_to`] give each position to, which may write another in its place.
trait Mover {
    fn offset(&mut self, file: FileId, offset: &mut u32);
    fn line(&mut self, file: FileId, line: &mut u32);
    fn lambda(&mut self, name: &mut Word);
}

fn span(span: &mut Span, mover: &mut dyn Mover) {
    mover.offset(span.file_id, &mut span.start.offset);
    mover.offset(span.file_id, &mut span.end.offset);
}

fn changed(root: &mut Changed, file: FileId, mover: &mut dyn Mover) {
    match root {
        Changed::Captured(offset) | Changed::Result(offset) | Changed::Inside(offset) => mover.offset(file, offset),
        Changed::This | Changed::HeldByThis | Changed::Parameter(_) | Changed::HeldByParameter(_) | Changed::Shared => {
        }
    }
}

fn roots(roots: &mut Roots, file: FileId, mover: &mut dyn Mover) {
    *roots = std::mem::take(roots)
        .into_iter()
        .map(|mut root| {
            changed(&mut root, file, mover);
            root
        })
        .collect();
}

fn body(body: &mut Body, mover: &mut dyn Mover) {
    match body {
        Body::Lambda(name) | Body::Binding(name) => mover.lambda(name),
        Body::Method(..)
        | Body::Condition(..)
        | Body::Accessor(..)
        | Body::InitialValue(..)
        | Body::Default(..)
        | Body::Constant(..) => {}
    }
}

fn runs(runs: &mut Runs, mover: &mut dyn Mover) {
    match runs {
        Runs::Body(run) => body(run, mover),
        Runs::Declared { .. } | Runs::Undeclared { .. } => {}
    }
}

fn function_value(value: &mut FunctionValue, mover: &mut dyn Mover) {
    runs(&mut value.runs, mover);
    span(&mut value.span, mover);
}

fn report(report: &mut Report, mover: &mut dyn Mover) {
    for (marked, _) in &mut report.annotations {
        span(marked, mover);
    }
}

fn fixed_call(call: &mut FixedCall, mover: &mut dyn Mover) {
    for callee in &mut call.callees {
        if let FunctionLikeIdentifier::Closure(name) = callee {
            mover.lambda(name);
        }
    }
    report(&mut call.reported, mover);
    if let Some(otherwise) = &mut call.otherwise {
        report(otherwise, mover);
    }
}

fn parallel(call: &mut Parallel, mover: &mut dyn Mover) {
    span(&mut call.span, mover);
    if let Some(run) = &mut call.runs {
        runs(run, mover);
    }
}

fn transaction(transaction: &mut Transaction, mover: &mut dyn Mover) {
    span(&mut transaction.span, mover);
    runs(&mut transaction.runs, mover);
}

fn after_routes(routes: &mut AfterRoutes, file: FileId, mover: &mut dyn Mover) {
    mover.line(file, &mut routes.line);
    for call in &mut routes.calls {
        span(&mut call.span, mover);
        for callee in &mut call.callees {
            body(callee, mover);
        }
    }
}

impl EffectSummary {
    /// Gives `mover` each position of the summary of a body of `file`, always in the same order.
    fn walk(&mut self, file: FileId, mover: &mut dyn Mover) {
        let Self {
            body: own,
            member: _,
            effects,
            attribute_reads,
            builds,
            calls,
            returns,
            returns_inside,
            changes,
            counts,
            transactions,
            function_values,
            opaque_calls,
            abstract_calls,
            uncopied_reads,
            parallel: parallel_calls,
            readonly_calls,
            fixed_calls,
            undeclared,
            uses_none,
            after_routes: routes,
            imports: _,
            scope: _,
        } = self;
        body(own, mover);
        for (_, at, _) in effects {
            span(at, mover);
        }
        for (_, at, _) in attribute_reads {
            span(at, mover);
        }
        for (_, at, _) in builds {
            span(at, mover);
        }
        for call in calls {
            body(&mut call.callee, mover);
            span(&mut call.span, mover);
            roots(&mut call.receiver, file, mover);
            roots(&mut call.held, file, mover);
            for argument in call.arguments.iter_mut().chain(&mut call.arguments_held) {
                roots(argument, file, mover);
            }
        }
        roots(returns, file, mover);
        roots(returns_inside, file, mover);
        for (root, at, _) in changes.iter_mut().chain(counts) {
            changed(root, file, mover);
            span(at, mover);
        }
        for each in transactions {
            transaction(each, mover);
        }
        for value in function_values {
            function_value(value, mover);
        }
        for (root, at, _, _) in opaque_calls {
            if let Some(root) = root {
                changed(root, file, mover);
            }
            span(at, mover);
        }
        for (root, at, _, method) in abstract_calls {
            if let Some(root) = root {
                changed(root, file, mover);
            }
            span(at, mover);
            body(method, mover);
        }
        for (root, at, _, _) in uncopied_reads {
            changed(root, file, mover);
            span(at, mover);
        }
        for call in parallel_calls {
            parallel(call, mover);
        }
        for call in readonly_calls {
            body(&mut call.callee, mover);
            span(&mut call.span, mover);
        }
        for call in fixed_calls {
            fixed_call(call, mover);
        }
        for (at, _) in undeclared {
            span(at, mover);
        }
        if let Some(at) = uses_none {
            span(at, mover);
        }
        if let Some(routes) = routes {
            after_routes(routes, file, mover);
        }
    }
}

/// The positions of the summaries of one file, each in the order [`EffectSummary::walk`] gives it.
#[derive(Default)]
struct Positions {
    offsets: Vec<u32>,
    lines: Vec<u32>,
    lambdas: Vec<Word>,
}

impl Positions {
    fn of(file: FileId, summaries: &[EffectSummary]) -> (Self, Vec<EffectSummary>) {
        let mut positions = Self::default();
        let mut walked = summaries.to_vec();
        for summary in &mut walked {
            summary.walk(file, &mut positions);
        }

        (positions, walked)
    }
}

impl Mover for Positions {
    fn offset(&mut self, _file: FileId, offset: &mut u32) {
        self.offsets.push(*offset);
    }

    fn line(&mut self, _file: FileId, line: &mut u32) {
        self.lines.push(*line);
    }

    fn lambda(&mut self, name: &mut Word) {
        self.lambdas.push(*name);
    }
}

/// The line and column a lambda's name ends with, as `{closure:app/Cart.sharp:12:5}` does.
fn lambda_place(name: Word) -> (u32, u32) {
    let mut parts = name.as_bytes().strip_suffix(b"}").unwrap_or_default().rsplit(|byte| *byte == b':');
    let mut number = || parts.next().and_then(|digits| std::str::from_utf8(digits).ok()?.parse().ok()).unwrap_or(0);
    let column = number();

    (number(), column)
}

/// Each position as its rank among its file's.
struct Ranks {
    offsets: Vec<u32>,
    lines: Vec<u32>,
    lambdas: Vec<(u32, u32)>,
}

impl Mover for Ranks {
    fn offset(&mut self, _file: FileId, offset: &mut u32) {
        *offset = self.offsets.binary_search(offset).map_or(*offset, |rank| rank as u32);
    }

    fn line(&mut self, _file: FileId, line: &mut u32) {
        *line = self.lines.binary_search(line).map_or(*line, |rank| rank as u32);
    }

    fn lambda(&mut self, name: &mut Word) {
        if let Ok(rank) = self.lambdas.binary_search(&lambda_place(*name)) {
            *name = word(format!("{{lambda {rank}}}").as_bytes());
        }
    }
}

/// The summaries of `file` with each position written as its rank among the file's, which an edit that only moves
/// lines leaves as they were.
#[must_use]
pub fn shape(file: FileId, summaries: &[EffectSummary]) -> Vec<EffectSummary> {
    let (positions, _) = Positions::of(file, summaries);
    let distinct = |values: Vec<u32>| values.into_iter().collect::<BTreeSet<_>>().into_iter().collect();
    let mut ranks = Ranks {
        offsets: distinct(positions.offsets),
        lines: distinct(positions.lines),
        lambdas: positions.lambdas.into_iter().map(lambda_place).collect::<BTreeSet<_>>().into_iter().collect(),
    };
    let mut ranked = summaries.to_vec();
    for summary in &mut ranked {
        summary.walk(file, &mut ranks);
    }

    ranked
}

/// Where each position of some files moved to.
#[derive(Default)]
pub struct Moves {
    offsets: HashMap<(FileId, u32), u32>,
    lines: HashMap<(FileId, u32), u32>,
    lambdas: HashMap<Word, Word>,
    /// The file of each body of those files, by its name after the move.
    bodies: HashMap<Body, FileId>,
}

impl Moves {
    /// Adds the moves of `file`, whose summaries were `before` and are `after`, two of one [`shape`].
    pub fn add(&mut self, file: FileId, before: &[EffectSummary], after: &[EffectSummary]) {
        let ((before, _), (after_positions, _)) = (Positions::of(file, before), Positions::of(file, after));
        let paired = |before: Vec<u32>, after: Vec<u32>| {
            before.into_iter().zip(after).map(move |(before, after)| ((file, before), after))
        };
        self.offsets.extend(paired(before.offsets, after_positions.offsets));
        self.lines.extend(paired(before.lines, after_positions.lines));
        self.lambdas.extend(before.lambdas.into_iter().zip(after_positions.lambdas));
        self.bodies.extend(after.iter().map(|summary| (summary.body, file)));
    }
}

impl Mover for &Moves {
    fn offset(&mut self, file: FileId, offset: &mut u32) {
        *offset = self.offsets.get(&(file, *offset)).copied().unwrap_or(*offset);
    }

    fn line(&mut self, file: FileId, line: &mut u32) {
        *line = self.lines.get(&(file, *line)).copied().unwrap_or(*line);
    }

    fn lambda(&mut self, name: &mut Word) {
        *name = self.lambdas.get(name).copied().unwrap_or(*name);
    }
}

/// Moves the positions of `item`, an item of a body of `file`, `None` when no position of that file moved.
fn item(item: &mut Item, file: Option<FileId>, mover: &mut dyn Mover) {
    // A root's offset is one of the body's own file.
    let root = |root: &mut Changed, mover: &mut dyn Mover| {
        if let Some(file) = file {
            changed(root, file, mover);
        }
    };
    match item {
        Item::Effect(_) | Item::AttributesOf(_) | Item::Builds(..) | Item::Unbuildable(..) => {}
        Item::Changed(changed) | Item::Uncopied(changed, _, _) => root(changed, mover),
        Item::Counts(changed, at, _) => {
            root(changed, mover);
            span(at, mover);
        }
        Item::Opaque(changed, _) => {
            if let Some(changed) = changed {
                root(changed, mover);
            }
        }
        Item::Abstract(changed, method) => {
            if let Some(changed) = changed {
                root(changed, mover);
            }
            body(method, mover);
        }
    }
}

impl Effects {
    /// Moves every position the solve holds by `moves`, so it stands for the solve of the files as they are now.
    pub fn move_to(&mut self, moves: &Moves) {
        let mut by_value = moves;
        let to: &mut dyn Mover = &mut by_value;
        let Self {
            bodies,
            names: _,
            standard_library: _,
            imports: _,
            scopes: _,
            index,
            solved,
            function_values,
            readonly_calls,
            fixed_calls,
            undeclared,
            uses_none,
            after_routes: routes,
            parallel: parallel_calls,
            transactions,
            calls: _,
            solved_from: _,
            moved,
        } = self;
        *moved = true;
        for each in bodies.iter_mut() {
            body(each, to);
        }
        index.clear();
        for (position, each) in bodies.iter().enumerate() {
            index.entry(*each).or_insert(position);
        }
        let file_of = |position: usize| bodies.get(position).and_then(|body| moves.bodies.get(body)).copied();
        for (position, items) in solved.iter_mut().enumerate() {
            for (each, origin) in items {
                item(each, file_of(position), to);
                span(&mut origin.span, to);
                if let Some((source, carried)) = &mut origin.via {
                    item(carried, file_of(*source), to);
                }
            }
        }
        for (value, _) in function_values {
            function_value(value, to);
        }
        for (call, _) in readonly_calls {
            body(&mut call.callee, to);
            span(&mut call.span, to);
        }
        for call in fixed_calls {
            fixed_call(call, to);
        }
        for (at, _, _) in undeclared {
            span(at, to);
        }
        for (at, _) in uses_none {
            span(at, to);
        }
        for each in routes {
            if let Some(file) = each.calls.first().map(|call| call.span.file_id) {
                after_routes(each, file, to);
            }
        }
        for (call, _) in parallel_calls {
            parallel(call, to);
        }
        for each in transactions {
            transaction(each, to);
        }
    }
}

/// The files a solve read, each with the ID of the summaries it read of it, which tells a later run the files whose
/// positions moved.
pub type SolvedFrom = Arc<Vec<(FileId, [u8; 32])>>;
