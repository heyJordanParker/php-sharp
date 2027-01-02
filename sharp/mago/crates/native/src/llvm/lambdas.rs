//! Which lambda a parameter always holds, so its function calls the lambda's own one, which LLVM can write in its
//! place.
//!
//! The front end writes a member of a collection, such as `map`, as a function of its own for each call, and most calls
//! write their lambda there. Such a function is named after the member and its own number, and only calls name it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::llvm::borrow;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Program;

/// The function of the lambda each parameter holds, by the function and the parameter's place.
pub(super) type Known = BTreeMap<(usize, usize), FunctionId>;

pub(super) fn known(program: &Program) -> Known {
    let slots: BTreeSet<usize> =
        program.classes.iter().flat_map(|class| &class.methods).flatten().map(|method| method.0).collect();
    let own = |id: usize| {
        let name = program.functions.get(id).map(|function| function.name.as_slice()).unwrap_or_default();
        let number = name.rsplit(|&byte| byte == b'$').next().unwrap_or_default();

        name.len() > number.len() && number == id.to_string().as_bytes() && !slots.contains(&id)
    };
    // What each call passes: one lambda's function, or none once two calls differ.
    let mut passed: BTreeMap<(usize, usize), Option<FunctionId>> = BTreeMap::new();
    for function in &program.functions {
        borrow::each_expression(&function.body, &mut |expression| {
            let Expression::Call(called, arguments) = expression else { return };
            if !own(called.0) {
                return;
            }
            for (place, argument) in arguments.iter().enumerate() {
                let lambda = lambda(program, argument);
                let known = passed.entry((called.0, place)).or_insert(lambda);
                if *known != lambda {
                    *known = None;
                }
            }
        });
    }

    passed.into_iter().filter_map(|(place, lambda)| Some((place, lambda?))).collect()
}

/// The function of the lambda the expression makes, which runs to its end when it is called.
fn lambda(program: &Program, expression: &Expression) -> Option<FunctionId> {
    match expression {
        Expression::At(_, value) | Expression::Then(_, value) => lambda(program, value),
        Expression::Initialize(object, class, _) if matches!(**object, Expression::Allocate(_)) => {
            let class = program.classes.get(class.0).filter(|class| class.name.starts_with(b"lambda@"))?;
            let id = class.methods.first().copied().flatten()?;
            let function = program.functions.get(id.0)?;

            (!function.asynchronous && function.yields.is_none()).then_some(id)
        }
        _ => None,
    }
}
