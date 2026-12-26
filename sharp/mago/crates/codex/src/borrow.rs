//! Spec section 2: which values a value borrows, so that no borrow of a `using` local outlives its block.
//!
//! A value borrows what a local holds when it is that local, a lambda that reads it, or an object whose constructor
//! keeps it. The scanner reads what each constructor keeps from its body, once, and the checker reads it from there.

use mago_names::ResolvedNames;
use mago_names::binding::Binding;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Node;
use mago_syntax::cst::PatternMatchArmBody;
use mago_word::Word;
use mago_word::word;

/// The constructor a value is handed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Constructor {
    /// `new Class(…)`, or `new Class.name(…)`.
    Of { class: Word, name: Option<Word> },
    /// The parent's constructor, which `: super(…)` calls.
    Super,
    /// The class's own main constructor, which `: this(…)` calls.
    This,
}

/// Which parameter of a constructor a value is passed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Passed {
    Place(u32),
    Named(Word),
}

/// One constructor a borrowed value goes into, which borrows it only if that constructor keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Handed {
    pub constructor: Constructor,
    pub passed: Passed,
}

/// That a value borrows `origin`, when every constructor in `handed` keeps what it is given.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Borrow {
    pub origin: u32,
    pub handed: Vec<Handed>,
    /// Whether a lambda that reads it holds it.
    pub lambda: bool,
}

/// What the value of `expression` borrows, where `local` gives what the local declared at an offset borrows.
pub fn borrowed(
    names: &ResolvedNames<'_>,
    expression: &Expression<'_>,
    local: &impl Fn(u32) -> Vec<Borrow>,
) -> Vec<Borrow> {
    let of = |expression: &Expression<'_>| borrowed(names, expression, local);

    match expression {
        Expression::ConstantAccess(access) => match names.binding(&access.name) {
            Some(Binding::Local(found)) => local(found.declaration.start.offset),
            _ => Vec::new(),
        },
        Expression::Parenthesized(parenthesized) => of(parenthesized.expression),
        Expression::As(cast) => of(cast.value),
        Expression::Conditional(conditional) => {
            let mut found = of(conditional.then.unwrap_or(conditional.condition));
            found.extend(of(conditional.r#else));

            found
        }
        Expression::Binary(binary) if matches!(binary.operator, BinaryOperator::NullCoalesce(_)) => {
            let mut found = of(binary.lhs);
            found.extend(of(binary.rhs));

            found
        }
        Expression::PatternMatch(pattern_match) => pattern_match
            .arms
            .iter()
            .filter_map(|arm| match arm.body() {
                PatternMatchArmBody::Expression(value) => Some(of(value)),
                PatternMatchArmBody::Block(_) => None,
            })
            .flatten()
            .collect(),
        Expression::Instantiation(instantiation) => handed(names, instantiation, local),
        Expression::ArrowFunction(_) | Expression::Closure(_) => {
            let mut found = Vec::new();
            read(names, Node::Expression(expression), local, &mut found);

            found
        }
        _ => Vec::new(),
    }
}

/// What the object `instantiation` creates borrows, if its constructor keeps it.
fn handed(
    names: &ResolvedNames<'_>,
    instantiation: &Instantiation<'_>,
    local: &impl Fn(u32) -> Vec<Borrow>,
) -> Vec<Borrow> {
    let class = match instantiation.class {
        Expression::Identifier(identifier) => names.get(identifier),
        Expression::ConstantAccess(access) => names.get(&access.name),
        _ => return Vec::new(),
    };
    let constructor = Constructor::Of {
        class: word(class),
        name: instantiation.constructor.as_ref().map(|constructor| word(constructor.name.value)),
    };
    let Some(arguments) = &instantiation.argument_list else {
        return Vec::new();
    };

    arguments_of(names, constructor, arguments.arguments.iter(), local)
}

/// What `arguments`, passed to `constructor`, borrow.
pub fn arguments_of<'ast, 'arena>(
    names: &ResolvedNames<'_>,
    constructor: Constructor,
    arguments: impl Iterator<Item = &'ast Argument<'arena>>,
    local: &impl Fn(u32) -> Vec<Borrow>,
) -> Vec<Borrow>
where
    'arena: 'ast,
{
    let mut found = Vec::new();
    for (place, argument) in arguments.enumerate() {
        let passed = match argument {
            Argument::Positional(argument) if argument.ellipsis.is_none() => Passed::Place(place as u32),
            Argument::Positional(_) => continue,
            Argument::Named(argument) => Passed::Named(word(argument.name.value)),
        };
        for mut borrow in borrowed(names, argument.value(), local) {
            borrow.handed.push(Handed { constructor, passed });
            found.push(borrow);
        }
    }

    found
}

/// Adds to `found` what each local `node` reads borrows, as a lambda holds it.
fn read(names: &ResolvedNames<'_>, node: Node<'_, '_>, local: &impl Fn(u32) -> Vec<Borrow>, found: &mut Vec<Borrow>) {
    if let Node::Expression(Expression::ConstantAccess(access)) = node
        && let Some(Binding::Local(read)) = names.binding(&access.name)
    {
        for mut borrow in local(read.declaration.start.offset) {
            borrow.lambda = true;
            if !found.contains(&borrow) {
                found.push(borrow);
            }
        }
    }

    node.visit_children(&mut |child| self::read(names, child, local, found));
}
