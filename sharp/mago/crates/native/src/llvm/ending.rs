//! Which function a console program ends with. What its locals still hold goes with the program's memory, which the
//! system takes back whole, so nothing lets go of it one object at a time.

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::only_reads;
use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Statement;

/// What the functions of sharp/runtime start with that make nothing but texts, numbers and collections of them. An
/// object of any other can hold a file or a program, which has to be closed.
const PLAIN: [&str; 17] = [
    "sharp_abs",
    "sharp_base",
    "sharp_bin2hex",
    "sharp_byte_values",
    "sharp_chr",
    "sharp_console_",
    "sharp_crc32",
    "sharp_hash_",
    "sharp_hex2bin",
    "sharp_html_",
    "sharp_json_",
    "sharp_list_",
    "sharp_max",
    "sharp_min",
    "sharp_pack_ints",
    "sharp_parse_",
    "sharp_table_",
];

/// The function the program's first one calls last, where that is its only call and all it does is make memory.
pub(super) fn last(program: &Program) -> Option<usize> {
    let mut calls = vec![0usize; program.functions.len()];
    let mut plain = true;
    for function in &program.functions {
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::Call(called, _) | Expression::New(_, called, _)) => calls[called.0] += 1,
            Node::Expression(Expression::Runtime(symbol, ..) | Expression::Mutate(symbol, ..)) => {
                plain &= only_reads(symbol) || PLAIN.iter().any(|start| symbol.starts_with(start));
            }
            Node::Expression(
                Expression::Given(..) | Expression::Named(..) | Expression::Parallel(..) | Expression::Begin(_),
            ) => plain = false,
            _ => {}
        });
    }
    // A slot of a class can run it too.
    for method in program.classes.iter().flat_map(|class| class.methods.iter().flatten()) {
        calls[method.0] += 1;
    }
    let mut last = None;
    each_in(&program.functions[program.main.0].body, &mut |node| match node {
        Node::Expression(Expression::Call(called, _)) => last = Some(called.0),
        Node::Statement(Statement::Loop { .. } | Statement::Try { .. }) => plain = false,
        _ => {}
    });

    last.filter(|&id| plain && calls[id] == 1)
}
