//! The code that a processor with wide registers runs in fewer steps.
//!
//! A program runs on every x86-64 processor, so its code uses the registers all of them have, which hold two `float`s.
//! A loop that does nothing but count and compute takes half the steps in registers of four. So a function with such a
//! loop is written twice, and its first copy goes on in the second where the processor has them, which sharp/runtime's
//! `sharp_wide` says.

use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::context::Context;
use inkwell::llvm_sys::LLVMTailCallKind;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::FunctionValue;

use super::Failure;
use super::Writer;
use super::borrow;
use super::borrow::Node;
use super::borrow::each_in;
use super::numbers;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;

/// The processors of the second copies: each one since 2013, and AMD's since 2015.
const PROCESSOR: &str = "x86-64-v3";

/// The most code of a function that LLVM mostly writes in its caller, where it gains from the registers of that one.
const WRITTEN_IN: usize = 120;

/// Which functions have a loop that wide registers run in fewer steps.
pub(super) fn gain(program: &Program) -> Vec<bool> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return vec![false; program.functions.len()];
    }
    let small: Vec<bool> =
        program.functions.iter().map(|function| !stops(function) && borrow::size(function) <= WRITTEN_IN).collect();
    // A small function may call others that only compute.
    let mut plain = vec![false; small.len()];
    loop {
        let found: Vec<bool> = program
            .functions
            .iter()
            .zip(&small)
            .map(|(function, small)| *small && computes(&function.body, &plain).is_some())
            .collect();
        if found == plain {
            break;
        }
        plain = found;
    }

    program
        .functions
        .iter()
        .map(|function| {
            let mut gains = false;
            each_in(&function.body, &mut |node| {
                if let Node::Statement(Statement::Loop { body, .. }) = node {
                    gains |= computes(body, &plain) == Some(true);
                }
            });

            gains && !stops(function) && !borrow::is_small(function)
        })
        .collect()
}

/// Whether the function is one that pauses, or that a trace keeps the arguments of.
fn stops(function: &Function) -> bool {
    let framed = function.body.iter().any(|statement| matches!(statement, Statement::Frame(..)));

    framed || function.asynchronous || function.yields.is_some()
}

/// Whether the code computes with `float`s or reads lists, or none for code that does more than compute.
fn computes(body: &[Statement], plain: &[bool]) -> Option<bool> {
    // LLVM runs several turns of a loop at once only where each turn goes to its end, and reads and writes lists alone.
    let (mut only, mut gains, mut reads, mut goes_on) = (true, false, false, true);
    each_in(body, &mut |node| match node {
        Node::Begin
        | Node::End
        | Node::Statement(
            Statement::Set(..)
            | Statement::If { .. }
            | Statement::Continue(_)
            | Statement::Evaluate(_)
            | Statement::Line(_)
            | Statement::End(_),
        )
        | Node::Expression(
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Local(_)
            | Expression::Assign(..)
            | Expression::Then(..)
            | Expression::Replace(..)
            | Expression::Within(..)
            | Expression::Numbers(..)
            | Expression::Number(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Conditional(..)
            | Expression::Count(_)
            | Expression::At(..)
            | Expression::IntToFloat(_),
        ) => {}
        Node::Statement(Statement::Break(_) | Statement::Return(_))
        | Node::Expression(Expression::Field(..) | Expression::SetField(..)) => goes_on = false,
        Node::Expression(Expression::Unary(operator, _)) => gains |= *operator == Unary::SquareRoot,
        Node::Expression(Expression::Binary(operator, kind, ..)) => {
            gains |= *kind == Type::Float;
            only &= matches!(kind, Type::Int | Type::Float | Type::Bool) && *operator != Binary::Power;
        }
        Node::Expression(Expression::Index(_, _, kind)) => {
            reads |= matches!(kind, Type::Int | Type::Float);
        }
        Node::Expression(Expression::SetElement(..)) => reads = true,
        Node::Expression(Expression::Call(called, _)) => {
            only &= plain.get(called.0).copied().unwrap_or(false);
        }
        Node::Expression(Expression::Runtime(symbol, kind, _)) => {
            gains |= *kind == Type::Float;
            only &= numbers::is_in_place(symbol);
        }
        _ => only = false,
    });

    only.then_some(gains || reads && goes_on)
}

/// Has the code of the function use what the wide processors have.
pub(super) fn mark<'context>(context: &'context Context, function: FunctionValue<'context>) {
    for (name, value) in [("target-cpu", PROCESSOR), ("tune-cpu", "generic")] {
        function.add_attribute(AttributeLoc::Function, context.create_string_attribute(name, value));
    }
}

/// Keeps the first copy where it is called, so a trace says it is called once.
pub(super) fn keep<'context>(context: &'context Context, function: FunctionValue<'context>) {
    let kept = context.create_enum_attribute(Attribute::get_named_enum_kind_id("noinline"), 0);
    function.add_attribute(AttributeLoc::Function, kept);
}

impl<'context> Writer<'context, '_, '_> {
    /// Goes on in the function's second copy where the processor has wide registers.
    pub(super) fn go_on_wide(&self, wide: FunctionValue<'context>) -> Result<(), Failure> {
        let byte = self.context.i8_type();
        let is_wide =
            self.module.get_global("sharp_wide").unwrap_or_else(|| self.module.add_global(byte, None, "sharp_wide"));
        let is_wide = self.builder.build_load(byte, is_wide.as_pointer_value(), "")?.into_int_value();
        let is_wide = self.builder.build_int_compare(inkwell::IntPredicate::NE, is_wide, byte.const_zero(), "")?;
        let (goes, stays) = (self.block("wide"), self.block("narrow"));
        self.builder.build_conditional_branch(is_wide, goes, stays)?;
        self.builder.position_at_end(goes);
        let given: Vec<BasicMetadataValueEnum<'context>> = self.function.get_param_iter().map(Into::into).collect();
        let call = self.builder.build_call(wide, &given, "")?;
        call.set_tail_call_kind(LLVMTailCallKind::LLVMTailCallKindMustTail);
        match call.try_as_basic_value().basic() {
            Some(value) => self.builder.build_return(Some(&value))?,
            None => self.builder.build_return(None)?,
        };
        self.builder.position_at_end(stays);

        Ok(())
    }
}
