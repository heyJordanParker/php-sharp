//! Whether a parameter by reference keeps its reference after the call ends, so the variable the caller passes must be
//! the value the reference holds, and not a copy written back once.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::Access;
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
        self.below(class)
            .into_iter()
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
            let place = (std::ptr::from_ref(list) as usize, position);
            if parameter.ampersand.is_none() || self.lets_go.borrow().contains(&place) || !read.insert(place) {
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
        // None of those keeps it, so no later question reads them again.
        self.lets_go.borrow_mut().extend(read);

        false
    }

    /// Whether a closure of these statements keeps the reference its parameter of the name takes. A closure it passes
    /// the parameter on to keeps none, since no other is a value.
    pub(super) fn closure_keeps(&self, statements: &[Statement<'_>], name: &[u8]) -> bool {
        let mut waiting = Vec::new();
        let kept = |statement: &Statement<'_>, waiting: &mut _| {
            let node = Node::Statement(statement);

            scope::runs_text(node) || lists_variables(node) || self.kept_in(node, name, waiting, true)
        };

        statements.iter().any(|statement| kept(statement, &mut waiting))
            || waiting.into_iter().any(|(reached, place)| self.keeps(vec![reached], place))
    }

    fn kept_by(&self, node: Node<'_, 'program>, name: &[u8], waiting: &mut Vec<(Reached<'program>, usize)>) -> bool {
        self.kept_in(node, name, waiting, false)
    }

    /// Whether the node keeps a reference to the variable. Each function it passes the variable to is added to
    /// `waiting`. A call of a value may keep anything, unless `calls_closures` says it runs a closure.
    fn kept_in(
        &self,
        node: Node<'_, '_>,
        name: &[u8],
        waiting: &mut Vec<(Reached<'program>, usize)>,
        calls_closures: bool,
    ) -> bool {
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
            let Some(called) = passed.name else { return !calls_closures || passed.method };
            for place in passed.places {
                let Some(place) = place else { return true };
                waiting.extend(self.named_functions(called, passed.method).into_iter().map(|one| (one, place)));
            }
        }
        let mut kept = false;
        node.visit_children(&mut |child| kept = kept || self.kept_in(child, name, waiting, calls_closures));

        kept
    }

    /// Each property of `$this` that a call in the class passes where the function keeps the reference, by name.
    pub(super) fn kept_properties(&self, class: usize) -> Vec<&'program [u8]> {
        let mut passes = Vec::new();
        for member in self.classes[class].members {
            property_passes(Node::ClassLikeMember(member), &mut passes);
        }

        passes
            .into_iter()
            .filter_map(|(target, place, name)| {
                let reached = match target {
                    Target::This(called) => self.reached_methods(class, called),
                    Target::New(short) => (0..self.classes.len())
                        .filter(|held| self.classes[*held].name == short)
                        .flat_map(|held| self.reached_methods(held, CONSTRUCTOR))
                        .collect(),
                };
                self.keeps(reached, place).then_some(name)
            })
            .collect()
    }

    /// Every method of the name that takes a parameter by reference, or every plain function of the name. A call's class
    /// isn't known before its function is written.
    fn named_functions(&self, name: &[u8], method: bool) -> Vec<Reached<'program>> {
        if !method {
            return self.free_reached(name);
        }

        let methods = self.taking_references.get_or_init(|| {
            let mut methods: HashMap<Vec<u8>, Vec<(usize, usize)>> = HashMap::default();
            for (class, declared) in self.classes.iter().enumerate() {
                for (place, member) in declared.members.iter().enumerate() {
                    if let ClassLikeMember::Method(one) = member
                        && one.parameter_list.parameters.iter().any(|parameter| parameter.ampersand.is_some())
                    {
                        methods.entry(one.name.value.to_ascii_lowercase()).or_default().push((class, place));
                    }
                }
            }

            methods
        });
        let reached = |&(class, place): &(usize, usize)| match self.classes[class].members.get(place)? {
            ClassLikeMember::Method(one) => match &one.body {
                MethodBody::Concrete(block) => Some((&one.parameter_list, block.statements.as_slice())),
                _ => None,
            },
            _ => None,
        };

        methods.get(&name.to_ascii_lowercase()).into_iter().flatten().filter_map(reached).collect()
    }
}

/// The function a call names, whether it is a method, and the list of arguments, when the node is a call.
fn called_by<'ast, 'arena>(
    node: Node<'ast, 'arena>,
) -> Option<(Option<&'arena [u8]>, bool, &'ast ArgumentList<'arena>)> {
    let selected = |selector: &ClassLikeMemberSelector<'arena>| match selector {
        ClassLikeMemberSelector::Identifier(identifier) => Some(identifier.value),
        _ => None,
    };
    let called = match node {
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

    Some(called)
}

/// What the node's call passes of the variable, when the node is a call that passes it.
fn passed_by<'arena>(node: Node<'_, 'arena>, name: &[u8]) -> Option<Passed<'arena>> {
    let (called, method, list) = called_by(node)?;
    let places: Vec<_> = list
        .arguments
        .iter()
        .enumerate()
        .filter_map(|(place, argument)| {
            let (value, place) = match argument {
                Argument::Positional(positional) => (positional.value, Some(place)),
                Argument::Named(named) => (named.value, None),
            };
            matches!(value, Expression::Variable(Variable::Direct(one)) if one.name == name).then_some(place)
        })
        .collect();

    (!places.is_empty()).then_some(Passed { name: called, method, places })
}

/// A call that passes a property of `$this`: the class it names, the function, the place and the property.
type Pass<'arena> = (Target<'arena>, usize, &'arena [u8]);

/// The class whose function a call that passes a property reaches.
#[derive(Clone, Copy)]
enum Target<'arena> {
    /// A method of the class the call stands in.
    This(&'arena [u8]),
    /// The constructor of the class a `new` names, by the last part of its name.
    New(&'arena [u8]),
}

/// Each property of `$this` that a call in the node passes to a method of the same class or to a constructor.
fn property_passes<'arena>(node: Node<'_, 'arena>, found: &mut Vec<Pass<'arena>>) {
    let target = match node {
        Node::MethodCall(call) if matches!(call.object, Expression::Variable(Variable::Direct(one)) if one.name == b"$this") => {
            match &call.method {
                ClassLikeMemberSelector::Identifier(name) => Some(Target::This(name.value)),
                _ => None,
            }
        }
        Node::Instantiation(new) => match new.class {
            Expression::Identifier(identifier) => {
                identifier.value().rsplit(|&byte| byte == b'\\').next().map(Target::New)
            }
            _ => None,
        },
        _ => None,
    };
    if let (Some(target), Some((_, _, list))) = (target, called_by(node)) {
        for (place, argument) in list.arguments.iter().enumerate() {
            if let Argument::Positional(positional) = argument
                && let Expression::Access(Access::Property(access)) = positional.value
                && matches!(access.object, Expression::Variable(Variable::Direct(one)) if one.name == b"$this")
                && let ClassLikeMemberSelector::Identifier(name) = &access.property
            {
                found.push((target, place, name.value));
            }
        }
    }
    node.visit_children(&mut |child| property_passes(child, found));
}
