//! Whether a parameter by reference keeps its reference after the call ends, so the variable the caller passes must be
//! the value the reference holds, and not a copy written back once.

use mago_hash::HashSet;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::CONSTRUCTOR;
use super::Front;
use super::included::lists_variables;
use super::scope;

/// The parameters and the statements of a function a call can reach.
pub(super) type Reached<'program> = (&'program FunctionLikeParameterList<'program>, &'program [Statement<'program>]);

/// The function a call names, and each place it passes the variable in, none for a named argument.
struct Passed<'arena> {
    name: Option<&'arena [u8]>,
    method: bool,
    places: Vec<Option<usize>>,
}

impl<'program> Front<'program> {
    /// The class's method and each one that replaces or implements it below the class.
    pub(super) fn reached_methods(&self, class: usize, name: &[u8]) -> Vec<Reached<'program>> {
        (0..self.classes.len())
            .filter(|&below| below == class || self.closure(below).contains(&class))
            .filter_map(|below| self.declaring(below, name))
            .filter_map(|(_, method)| match &method.body {
                MethodBody::Concrete(block) => Some((&method.parameter_list, block.statements.as_slice())),
                _ => None,
            })
            .collect()
    }

    /// Whether any of the functions keeps the reference its parameter at the position takes, itself or through a
    /// function it passes the parameter on to.
    pub(super) fn keeps(&self, reached: Vec<Reached<'program>>, position: usize) -> bool {
        let mut read: HashSet<(usize, usize)> = HashSet::default();
        let mut waiting: Vec<(Reached<'program>, usize)> = reached.into_iter().map(|one| (one, position)).collect();
        while let Some(((list, statements), position)) = waiting.pop() {
            let Some(parameter) = list.parameters.iter().nth(position) else { continue };
            if parameter.ampersand.is_none() || !read.insert((std::ptr::from_ref(list) as usize, position)) {
                continue;
            }
            let name = parameter.variable.name;
            for statement in statements {
                let node = Node::Statement(statement);
                if scope::runs_text(node) || lists_variables(node) || self.kept_by(node, name, &mut waiting) {
                    return true;
                }
            }
        }

        false
    }

    /// Whether the node keeps a reference to the variable. Each function it passes the variable to is added to
    /// `waiting`.
    fn kept_by(&self, node: Node<'_, 'program>, name: &[u8], waiting: &mut Vec<(Reached<'program>, usize)>) -> bool {
        let is_variable = |expression: &Expression<'_>| matches!(expression, Expression::Variable(Variable::Direct(one)) if one.name == name);
        match node {
            Node::Closure(closure) => {
                let used = closure.use_clause.iter().flat_map(|clause| clause.variables.iter());
                return used.into_iter().any(|one| one.ampersand.is_some() && one.variable.name == name);
            }
            // An arrow function takes a copy of each variable it reads.
            Node::ArrowFunction(_) => return false,
            Node::UnaryPrefix(prefix)
                if matches!(prefix.operator, UnaryPrefixOperator::Reference(_)) && is_variable(prefix.operand) =>
            {
                return true;
            }
            _ => {}
        }
        if let Some(passed) = passed_by(node, name) {
            // A call of a value or of a computed name may keep anything.
            let Some(called) = passed.name else { return true };
            for place in passed.places {
                let Some(place) = place else { return true };
                waiting.extend(self.named_functions(called, passed.method).into_iter().map(|one| (one, place)));
            }
        }
        let mut kept = false;
        node.visit_children(&mut |child| kept = kept || self.kept_by(child, name, waiting));

        kept
    }

    /// Every method, or every plain function, of the name. A call's class isn't known before its function is written.
    fn named_functions(&self, name: &[u8], method: bool) -> Vec<Reached<'program>> {
        if !method {
            return self.free_reached(name);
        }

        self.classes
            .iter()
            .flat_map(|declared| declared.members.iter())
            .filter_map(|member| match member {
                ClassLikeMember::Method(one) if one.name.value.eq_ignore_ascii_case(name) => match &one.body {
                    MethodBody::Concrete(block) => Some((&one.parameter_list, block.statements.as_slice())),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }
}

/// What the node's call passes of the variable, when the node is a call that passes it.
fn passed_by<'arena>(node: Node<'_, 'arena>, name: &[u8]) -> Option<Passed<'arena>> {
    let selected = |selector: &ClassLikeMemberSelector<'arena>| match selector {
        ClassLikeMemberSelector::Identifier(identifier) => Some(identifier.value),
        _ => None,
    };
    let (called, method, list): (_, _, &ArgumentList<'arena>) = match node {
        Node::FunctionCall(call) => {
            let called = match call.function {
                Expression::Identifier(identifier) => Some(identifier.value().rsplit(|&byte| byte == b'\\').next()?),
                _ => None,
            };
            (called, false, &call.argument_list)
        }
        Node::MethodCall(call) => (selected(&call.method), true, &call.argument_list),
        Node::NullSafeMethodCall(call) => (selected(&call.method), true, &call.argument_list),
        Node::StaticMethodCall(call) => (selected(&call.method), true, &call.argument_list),
        Node::Instantiation(new) => (Some(CONSTRUCTOR), true, new.argument_list.as_ref()?),
        _ => return None,
    };
    let places: Vec<_> = list
        .arguments
        .iter()
        .enumerate()
        .filter_map(|(place, argument)| {
            let (value, place) = match argument {
                Argument::Positional(positional) => (positional.value, Some(place)),
                Argument::Named(named) => (named.value, None),
            };
            matches!(value, Expression::Variable(Variable::Direct(one)) if one.name == name)
                .then_some(place)
        })
        .collect();

    (!places.is_empty()).then_some(Passed { name: called, method, places })
}
