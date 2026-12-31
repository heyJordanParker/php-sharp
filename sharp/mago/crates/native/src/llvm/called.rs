//! Leaves out the methods no code can call.
//!
//! An object's table holds each method of an interface its class implements, so a program held every one of them: the
//! `Console` a program writes to also reads keys, asks questions and draws screens. A program is compiled whole, so the
//! compiler sees which slots of a table its code calls from where it starts, and which classes it makes objects of.
//! Any other method leaves the table, and a function nothing reaches has no code.

use mago_hash::HashSet;

use crate::mir::ClassId;
use crate::mir::FunctionId;
use crate::mir::Json;
use crate::mir::JsonRead;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_called(mut program: Program) -> Program {
    // PHP's code finds a class and what it declares by name.
    if super::unused::finds_by_name(&program) || program.classes.iter().any(|class| class.numbered) {
        return program;
    }
    let called = Called::of(&mut program);
    for (class, made) in program.classes.iter_mut().zip(&called.classes) {
        for (slot, method) in class.methods.iter_mut().enumerate() {
            if !made || !called.slots.contains(&slot) {
                *method = None;
            }
        }
    }
    for (function, reached) in program.functions.iter_mut().zip(&called.functions) {
        if !reached {
            function.locals.truncate(function.parameters);
            function.returns = None;
            function.asynchronous = false;
            function.yields = None;
            function.body = vec![Statement::Return(None)];
        }
    }

    program
}

struct Called {
    functions: Vec<bool>,
    waiting: Vec<usize>,
    /// The classes code names, one of which every object is of.
    classes: Vec<bool>,
    slots: HashSet<usize>,
}

impl Called {
    fn of(program: &mut Program) -> Self {
        let mut called = Self {
            functions: vec![false; program.functions.len()],
            waiting: Vec::new(),
            classes: program.classes.iter().map(|class| class.exception.is_some()).collect(),
            slots: HashSet::default(),
        };
        called.runs(program.main);
        if let Some(worker) = program.worker {
            called.runs(worker.start);
            called.runs(worker.stop);
            called.classes[worker.kept.0] = true;
        }
        for (id, function) in program.functions.iter().enumerate() {
            if function.name.to_ascii_lowercase().ends_with(b"::__destruct") {
                called.runs(FunctionId(id));
            }
        }
        // The table of each class names these, whether or not code asks for them.
        for class in &program.classes {
            let fields = match &class.json {
                Some(Json::Value(field) | Json::Secret(field)) => vec![field],
                Some(Json::Object { fields, .. }) => fields.iter().map(|member| &member.held).collect(),
                None => Vec::new(),
            };
            let written = fields.into_iter().filter_map(|field| match field {
                JsonRead::Call(function) => Some(*function),
                JsonRead::Slot(..) => None,
            });
            let compared = class.keyed.into_iter().flat_map(<[FunctionId; 2]>::from);
            for function in written.chain(compared).chain(class.writes) {
                called.runs(function);
            }
        }
        loop {
            while let Some(id) = called.waiting.pop() {
                let mut body = std::mem::take(&mut program.functions[id].body);
                walk::statements(&mut body, &mut called);
                program.functions[id].body = body;
            }
            for at in 0..program.classes.len() {
                if called.classes[at] {
                    for (slot, method) in program.classes[at].methods.iter().enumerate() {
                        if let Some(method) = method
                            && called.slots.contains(&slot)
                        {
                            called.runs(*method);
                        }
                    }
                }
            }
            if called.waiting.is_empty() {
                return called;
            }
        }
    }

    fn runs(&mut self, function: FunctionId) {
        if !std::mem::replace(&mut self.functions[function.0], true) {
            self.waiting.push(function.0);
        }
    }
}

impl Change for Called {
    fn class(&mut self, class: &mut ClassId) {
        self.classes[class.0] = true;
    }

    fn function(&mut self, function: &mut FunctionId) {
        self.runs(*function);
    }

    fn slot(&mut self, slot: &mut usize) {
        self.slots.insert(*slot);
    }
}
