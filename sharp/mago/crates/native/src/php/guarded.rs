//! A class that a statement declares, such as one inside `if (!class_exists(...))`, and the classes that extend it.
//!
//! Two files may declare one name, so each declaration is compiled on its own, and a class that extends the name is
//! compiled once for each. Its full name ends in [`MARK`] and the hash of its declaration's text, by which the
//! statement that runs finds it.

use std::cmp::Ordering;

use mago_allocator::Arena;
use mago_allocator::LocalArena;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefixOperator;

use super::Declared;
use super::NEW;
use super::Unit;
use super::Unsupported;
use super::find;
use super::mir;
use crate::constants::Constant;
use crate::constants::constant;

/// Stands between a class's name and what sets its declaration apart. No name PHP writes holds it.
pub(super) const MARK: u8 = 1;

/// Stands before the hash and before the file of a class [`running`] gives.
pub(super) const RUNS: u8 = 2;

impl super::Front<'_> {
    /// What runs before an expression that uses a compiled class by its name: the files of the class and of those it
    /// extends, parents first.
    pub(super) fn loads(&self, expression: &Expression<'_>) -> Vec<mir::Expression> {
        if self.script || self.running.is_empty() {
            return Vec::new();
        }
        let class = match expression {
            Expression::Instantiation(new) => new.class,
            Expression::Call(Call::StaticMethod(call)) => call.class,
            // PHP loads no class for its own `::class`.
            Expression::Access(Access::ClassConstant(access)) if !matches!(&access.constant, ClassLikeConstantSelector::Identifier(name) if name.value == b"class") => {
                access.class
            }
            Expression::Access(Access::StaticProperty(access)) => access.class,
            _ => return Vec::new(),
        };
        let Expression::Identifier(name) = class else {
            return Vec::new();
        };
        let Some(class) = self.class_at(name) else {
            return Vec::new();
        };
        let load = |at: usize| {
            let name = mir::Expression::Text(shown(self.classes[at].full).to_vec());

            mir::Expression::Runtime("sharp_load_class", mir::Type::Mixed, vec![name])
        };
        let above = self.closure(class).into_iter().rev();

        above.filter(|at| self.running.contains_key(at)).map(load).collect()
    }

    /// Compiles each declaration of a late name, since the one that runs can be any of them.
    pub(super) fn reach_late(&mut self, name: &[u8]) -> Result<(), Unsupported> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        for class in 0..self.classes.len() {
            if shown(self.classes[class].full).eq_ignore_ascii_case(name) {
                if !self.is_abstract(class) {
                    self.made.insert(class);
                    // A class is made by name only where it holds what makes it.
                    self.function_of(class, NEW);
                }
                // The statements that declare its parents bind them, so each is compiled too.
                let mut at = Some(class);
                while let Some(held) = at {
                    self.use_class(held)?;
                    at = self.parent_of(held)?;
                }
            }
        }

        Ok(())
    }
}

/// The name PHP shows for a class's full name, which is the part before [`MARK`].
pub(super) fn shown(full: &[u8]) -> &[u8] {
    full.split(|byte| *byte == MARK).next().unwrap_or(full)
}

/// FNV-1a of the declaration's text, which the file has when the program compiles and when it runs.
pub(super) fn hash(source: &[u8], node: &Class<'_>) -> u64 {
    let span = node.span();
    let text = source.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default();

    text.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3))
}

/// Whether the file does more than declare, as one that requires another at its top does.
pub(super) fn runs_more(statements: &[Statement<'_>]) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Namespace(namespace) => runs_more(namespace.statements().as_slice()),
        Statement::OpeningTag(_)
        | Statement::ClosingTag(_)
        | Statement::Declare(_)
        | Statement::Use(_)
        | Statement::Class(_)
        | Statement::Interface(_)
        | Statement::Trait(_)
        | Statement::Enum(_)
        | Statement::Constant(_)
        | Statement::Function(_)
        | Statement::Noop(_) => false,
        _ => true,
    })
}

/// What ends the compiled name of each class no statement guards, in a file that does more than declare: its text's
/// hash and the file, which its first use runs.
pub(super) fn running(classes: &[Declared<'_>], sources: &[(&str, &[u8])], runs: &[bool]) -> HashMap<usize, Vec<u8>> {
    let loaded = |(at, held): (usize, &Declared<'_>)| {
        let node = held.class.filter(|_| runs.get(held.unit) == Some(&true) && !held.full.contains(&MARK))?;
        let (file, source) = sources.get(held.unit)?;
        let hash = format!("{:x}", hash(source, node));

        Some((at, [&[RUNS], hash.as_bytes(), &[RUNS], file.as_bytes()].concat()))
    };

    classes.iter().enumerate().filter_map(loaded).collect()
}

/// Adds the classes declared inside an `if` to those found, and gives each one's place.
pub(super) fn find_guarded<'program>(
    node: Node<'program, 'program>,
    guarded: bool,
    unit: &Unit<'_, 'program>,
    found: &mut Vec<Declared<'program>>,
    places: &mut Vec<usize>,
) {
    if guarded && let Node::Statement(statement @ Statement::Class(_)) = node {
        places.push(found.len());
        find(std::slice::from_ref(statement), unit, found);
    }
    if never(node) {
        return;
    }
    let guarded = guarded || matches!(node, Node::If(_));
    node.visit_children(&mut |child| find_guarded(child, guarded, unit, found, places));
}

/// Adds the interfaces, traits and enums declared inside an `if`, as a polyfill declares them.
pub(super) fn find_types<'program>(
    node: Node<'program, 'program>,
    guarded: bool,
    unit: &Unit<'_, 'program>,
    found: &mut Vec<Declared<'program>>,
) {
    let declares = |statement: &Statement<'_>| {
        matches!(statement, Statement::Interface(_) | Statement::Trait(_) | Statement::Enum(_))
    };
    if guarded
        && let Node::Statement(statement) = node
        && declares(statement)
    {
        find(std::slice::from_ref(statement), unit, found);
    }
    if never(node) {
        return;
    }
    let guarded = guarded || matches!(node, Node::If(_));
    node.visit_children(&mut |child| find_types(child, guarded, unit, found));
}

/// Adds each of those to the program's classes, where no file declares the name with no `if` around it, no earlier one
/// has it, and it is none of PHP's own. The program has one declaration of such a name, so no statement chooses one.
pub(super) fn keep_types<'program>(types: Vec<Declared<'program>>, classes: &mut Vec<Declared<'program>>) {
    for declared in types {
        let taken = classes.iter().any(|held| held.full.eq_ignore_ascii_case(declared.full));
        if !taken && !super::classes::is_runtime_class(declared.full) {
            classes.push(declared);
        }
    }
}

/// Whether the node is an `if` whose condition the version of PHP alone makes false, with nothing else to run.
fn never(node: Node<'_, '_>) -> bool {
    let Node::If(held) = node else {
        return false;
    };
    let alone = match &held.body {
        IfBody::Statement(body) => body.else_if_clauses.is_empty() && body.else_clause.is_none(),
        IfBody::ColonDelimited(body) => body.else_if_clauses.is_empty() && body.else_clause.is_none(),
    };

    alone && of_version(held.condition) == Some(false)
}

/// What the condition says, where the version of PHP alone decides it.
fn of_version(condition: &Expression<'_>) -> Option<bool> {
    match condition {
        Expression::Parenthesized(held) => of_version(held.expression),
        Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::Not(_)) => {
            of_version(unary.operand).map(|says| !says)
        }
        Expression::Binary(binary) => {
            let compared = || Some(version(binary.lhs)?.cmp(&version(binary.rhs)?));
            match binary.operator {
                BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => {
                    match (of_version(binary.lhs), of_version(binary.rhs)) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    }
                }
                BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => {
                    match (of_version(binary.lhs), of_version(binary.rhs)) {
                        (Some(true), _) | (_, Some(true)) => Some(true),
                        (Some(false), Some(false)) => Some(false),
                        _ => None,
                    }
                }
                BinaryOperator::LessThan(_) => compared().map(Ordering::is_lt),
                BinaryOperator::LessThanOrEqual(_) => compared().map(Ordering::is_le),
                BinaryOperator::GreaterThan(_) => compared().map(Ordering::is_gt),
                BinaryOperator::GreaterThanOrEqual(_) => compared().map(Ordering::is_ge),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The number, or the version of PHP the constant gives.
fn version(value: &Expression<'_>) -> Option<u64> {
    match value {
        Expression::Literal(Literal::Integer(number)) => number.value,
        Expression::ConstantAccess(access) => {
            let name = access.name.value();
            match constant(name.strip_prefix(b"\\").unwrap_or(name)) {
                Some(Constant::Int(number)) if name.ends_with(b"_VERSION_ID") => u64::try_from(number).ok(),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Gives each guarded declaration its own full name, and each class below one a copy for each of them. It returns the
/// names, in lower case, that stand for a class only once a statement ran.
pub(super) fn expand<'program>(
    arena: &'program LocalArena,
    sources: &[(&str, &[u8])],
    classes: &mut Vec<Declared<'program>>,
    places: &[usize],
    runs: &[bool],
) -> HashSet<Vec<u8>> {
    let marked = |full: &[u8], mark: String| -> &'program [u8] {
        let name = [full, &[MARK], mark.as_bytes()].concat();

        arena.alloc_slice_copy(&name)
    };
    let hashed = |held: &Declared<'program>| {
        let source = sources.get(held.unit).map_or(&[][..], |(_, source)| source);

        held.class.map_or(0, |node| hash(source, node))
    };
    let mut late: HashSet<Vec<u8>> = HashSet::default();
    for &at in places {
        let mark = format!("{:x}", hashed(&classes[at]));
        late.insert(classes[at].full.to_ascii_lowercase());
        classes[at].full = marked(classes[at].full, mark);
    }
    while let Some((at, parent)) = classes.iter().enumerate().find_map(|(at, held)| {
        let parent = held.parent.filter(|parent| !parent.contains(&MARK))?;

        late.contains(&parent.to_ascii_lowercase()).then_some((at, parent))
    }) {
        let child = classes[at].clone();
        let own = hashed(&child);
        let declarations: Vec<&[u8]> = classes
            .iter()
            .map(|held| held.full)
            .filter(|full| full.contains(&MARK) && shown(full).eq_ignore_ascii_case(parent))
            .collect();
        late.insert(shown(child.full).to_ascii_lowercase());
        // A class that is guarded itself keeps its mark under each parent.
        // The first use of a class whose own file does more than declare runs that file.
        let file = sources.get(child.unit).filter(|_| runs.get(child.unit) == Some(&true));
        for (number, &declaration) in declarations.iter().enumerate() {
            let mut copy = child.clone();
            copy.full = marked(shown(child.full), format!("{own:x}.{number}"));
            if let Some((file, _)) = file {
                copy.full = marked(copy.full, (*file).to_owned());
            }
            copy.parent = Some(declaration);
            if number == 0 {
                classes[at] = copy;
            } else {
                classes.push(copy);
            }
        }
    }

    late
}
