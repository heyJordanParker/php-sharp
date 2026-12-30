//! Cuts only the parts out of a `string` that code reads.
//!
//! Code that reads a line of a table splits it, and takes some of its cells by their places: `const cells =
//! line.split(","); names.add(cells[1]);`. Where a function reads the list of the parts in no other way, only those are
//! cut out, and no list is made. A part the text does not have is still asked of the list of them all, which throws.

use std::collections::BTreeMap;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::without_site;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The most parts that are each cut from the start of their text.
const MOST: usize = 6;

pub(super) fn with_parted(mut program: Program) -> Program {
    let splits: Vec<bool> = program.functions.iter().map(|function| function.name.ends_with(SPLIT)).collect();
    if !splits.contains(&true) {
        return program;
    }
    for function in &mut program.functions {
        let mut parted = found(function, &splits);
        if parted.0.is_empty() {
            continue;
        }
        let mut local = |kind| {
            function.locals.push(kind);

            Local(function.locals.len() - 1)
        };
        for cut in parted.0.values_mut() {
            cut.text = local(Type::Text);
            cut.count = local(Type::Int);
            for part in cut.parts.values_mut() {
                *part = local(Type::Text);
            }
        }
        let mut body = function.body.clone();
        parted.statements(&mut body);
        walk::statements(&mut body, &mut Reads(&parted));
        let mut left = Names(vec![0; function.locals.len()]);
        walk::statements(&mut body, &mut left);
        // A list a part of an expression sets leaves the function as it is.
        if parted.0.keys().all(|&list| left.0[list] == 0) {
            function.body = body;
        }
    }

    program
}

/// The end of the name of the library's function that splits a text.
const SPLIT: &[u8] = b"StringMembers::split";

/// The call that splits a text at each delimiter, without its site.
fn split<'value>(value: &'value Expression, splits: &[bool]) -> Option<&'value Expression> {
    let call = without_site(value);
    let Expression::Call(called, given) = call else {
        return None;
    };
    let plain = splits[called.0]
        && matches!(given.as_slice(), [_, Expression::Text(delimiter), Expression::Int(0)] if !delimiter.is_empty());

    plain.then_some(call)
}

/// The text a list is split from, how many parts it has where code asks, and each part that is read.
struct Cut {
    call: Expression,
    text: Local,
    count: Local,
    counts: bool,
    parts: BTreeMap<i64, Local>,
}

struct Parted(BTreeMap<usize, Cut>);

/// Each list one split of a text gives, which the function only counts and reads at known places.
fn found(function: &Function, splits: &[bool]) -> Parted {
    let mut found: BTreeMap<usize, Cut> = BTreeMap::new();
    let mut sets = vec![0; function.locals.len()];
    each_in(&function.body, &mut |node| {
        if let Node::Statement(Statement::Set(list, value)) = node
            && list.0 >= function.parameters
            && function.locals[list.0] == Type::List(Element::Counted)
        {
            sets[list.0] += 1;
            if let Some(call) = split(value, splits) {
                let cut = Cut { call: call.clone(), text: *list, count: *list, counts: false, parts: BTreeMap::new() };
                found.insert(list.0, cut);
            }
        }
    });
    if found.is_empty() {
        return Parted(found);
    }
    let mut understood = sets.clone();
    each_in(&function.body, &mut |node| match node {
        Node::Expression(Expression::Index(list, at, _)) => {
            if let (Expression::Local(list), Expression::Int(at @ 0..)) = (without_site(list), without_site(at))
                && let Some(cut) = found.get_mut(&list.0)
            {
                understood[list.0] += 1;
                cut.parts.insert(*at, *list);
            }
        }
        Node::Expression(Expression::Count(list)) => {
            if let Expression::Local(list) = without_site(list)
                && let Some(cut) = found.get_mut(&list.0)
            {
                understood[list.0] += 1;
                cut.counts = true;
            }
        }
        _ => {}
    });
    let mut names = Names(vec![0; function.locals.len()]);
    walk::statements(&mut function.body.clone(), &mut names);
    found.retain(|&list, cut| sets[list] == 1 && names.0[list] == understood[list] && cut.parts.len() <= MOST);

    Parted(found)
}

/// How many places name each local.
struct Names(Vec<usize>);

impl Change for Names {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

impl Parted {
    fn statements(&self, statements: &mut Vec<Statement>) {
        let mut at = 0;
        while at < statements.len() {
            if let Statement::Set(list, _) = &statements[at]
                && let Some(cut) = self.0.get(&list.0)
            {
                let written = cut.written();
                let count = written.len();
                statements.splice(at..=at, written);
                at += count;
                continue;
            }
            match &mut statements[at] {
                Statement::If { then, otherwise, .. } => {
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { body, step, .. } => {
                    self.statements(body);
                    self.statements(step);
                }
                Statement::ForEach { body, .. } => self.statements(body),
                Statement::Try { body, catches, finally } => {
                    self.statements(body);
                    for catch in catches {
                        self.statements(&mut catch.body);
                    }
                    self.statements(finally);
                }
                _ => {}
            }
            at += 1;
        }
    }
}

impl Cut {
    fn given(&self) -> &[Expression] {
        match &self.call {
            Expression::Call(_, given) => given,
            _ => &[],
        }
    }

    /// What cuts each part the code reads.
    fn written(&self) -> Vec<Statement> {
        let [text, delimiter, _] = self.given() else {
            return Vec::new();
        };
        let mut written = vec![Statement::Set(self.text, text.clone())];
        let given = |more: Option<i64>| {
            let more = more.map(Expression::Int);

            [Expression::Local(self.text), delimiter.clone()].into_iter().chain(more).collect()
        };
        if self.counts {
            let count = Expression::Runtime("sharp_text_parts", Type::Int, given(None));
            written.push(Statement::Set(self.count, count));
        }
        for (&at, &part) in &self.parts {
            let cut = Expression::Runtime("sharp_text_part", Type::Text, given(Some(at)));
            written.push(Statement::Set(part, cut));
        }

        written
    }

    /// The list of every part, of the text that is held.
    fn every(&self) -> Expression {
        let mut every = self.call.clone();
        if let Expression::Call(_, given) = &mut every {
            given[0] = Expression::Local(self.text);
        }

        every
    }
}

/// Reads the parts in place of the list.
struct Reads<'function>(&'function Parted);

impl Change for Reads<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let read = match &*found {
            Expression::Count(list) => match without_site(list) {
                Expression::Local(list) => self.0.0.get(&list.0).map(|cut| Expression::Local(cut.count)),
                _ => None,
            },
            Expression::Index(list, at, kind) => match (without_site(list), without_site(at)) {
                (Expression::Local(list), Expression::Int(at)) => self.0.0.get(&list.0).map(|cut| {
                    let part = Expression::Local(cut.parts[at]);
                    let missing = Expression::IsNull(Box::new(part.clone()));
                    let throws = Expression::Index(Box::new(cut.every()), Box::new(Expression::Int(*at)), *kind);

                    Expression::Conditional(Box::new(missing), Box::new(throws), Box::new(part))
                }),
                _ => None,
            },
            _ => None,
        };
        let Some(read) = read else {
            return false;
        };
        *found = read;

        true
    }
}
