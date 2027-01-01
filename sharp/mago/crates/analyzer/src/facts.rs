//! What a path knows, and whether it gives a method's `when`, spec section 7.
//!
//! A fact is a test as the path passed it. A branch adds its own, a join keeps what both sides hold, and a write removes
//! each that names the target. A comparison of whole numbers is given when the facts and its opposite have no
//! whole-number solution, and any other test when a fact is the same test or its values are constants.

use std::rc::Rc;

use crate::statement::function_like::FunctionLikeBody;
use crate::utils::names::display_class_like_name;
use crate::utils::names::display_sharp_type;
use crate::utils::quoted_source;
use mago_codex::condition::Term;
use mago_codex::condition::TermSource;
use mago_codex::condition::takes;
use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::union::TUnion;
use mago_codex::visibility::Visibility;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::binding::Binding;
use mago_names::binding::LocalKind;
use mago_names::display_sharp_member;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::ConstructorInitializer;
use mago_syntax::cst::Expression;
use mago_syntax::cst::For;
use mago_syntax::cst::ForBody;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::PatternMatchArm;
use mago_syntax::cst::PatternMatchArmBody;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::WhileBody;
use mago_word::Word;
use mago_word::word;

use crate::artifacts::AnalysisArtifacts;
use crate::artifacts::CallTarget;
use crate::code::IssueCode;
use crate::context::Context;

mod omega;
mod proof;

/// Whether `term` is a call that only counts what it is given: PHP's `count`, `strlen` and `mb_strlen`, or the size of a
/// `Map` or a `Set`. A count only reads, and is never below zero.
fn counts(term: &Term) -> bool {
    let Term::Call { object: None, class, name, .. } = term else {
        return false;
    };

    match class {
        None => matches!(name.as_bytes(), b"count" | b"strlen" | b"mb_strlen"),
        Some(class) => class.as_bytes() == b"Sharp\\Internal" && name.as_bytes() == b"size",
    }
}

/// What one path knows.
#[derive(Debug, Clone, Default)]
struct Facts {
    /// Each test the path passed, and whether it was true.
    known: Vec<(Term, bool)>,
    /// Each local that holds a plain number, text or list, by where it is declared.
    values: Vec<(u32, Term)>,
}

/// One body being read.
struct Path<'walk, 'ctx, 'arena> {
    context: &'walk mut Context<'ctx, 'arena>,
    artifacts: &'walk AnalysisArtifacts,
    class: Option<Word>,
    /// The type of each value a test names.
    types: HashMap<Term, Rc<TUnion>>,
    /// The locals that are never written again: `const` ones.
    constants: HashSet<u32>,
}

/// What the body knows when it starts: what its own `when` states, or the one of those it takes.
fn start(context: &Context<'_, '_>, class: Option<Word>, method: &FunctionLikeMetadata, parameters: &[Span]) -> Facts {
    let mut facts = Facts::default();
    let Some(class) = class.filter(|_| method.kind.is_method()) else {
        return facts;
    };

    let locals: Vec<Term> = parameters
        .iter()
        .zip(&method.parameters)
        .map(|(span, parameter)| Term::Local { name: word(bare(parameter.name.0)), declaration: span.start.offset })
        .collect();
    let condition = takes(context.codebase, class, method.name)
        .iter()
        .filter_map(|taken| context.codebase.get_method(taken.get_class_name(), taken.get_method_name()))
        .filter_map(|metadata| metadata.condition.as_deref())
        .map(|condition| condition.called_with(&Term::This, &locals))
        .reduce(|left, right| Term::Binary { operator: word(b"||"), left: Box::new(left), right: Box::new(right) });
    if let Some(condition) = condition {
        facts.known.push((condition, true));
    }

    facts
}

/// Refuses each call in the body of `method`, whose parameters are declared at `parameters`, that doesn't show the
/// `when` of the method it runs. A constructor's `initializer` runs before its body.
pub(crate) fn check_calls<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    class: Option<Word>,
    method: &FunctionLikeMetadata,
    parameters: Vec<Span>,
    initializer: Option<&ConstructorInitializer<'arena>>,
    body: FunctionLikeBody<'_, 'arena>,
) {
    if !context.dialect.is_sharp() || !(context.codebase.has_conditions() || artifacts.has_list_index) {
        return;
    }

    let mut facts = start(context, class, method, &parameters);
    let mut path = Path { context, artifacts, class, types: HashMap::default(), constants: HashSet::default() };
    if let Some(initializer) = initializer {
        path.parts(Node::ConstructorInitializer(initializer), &mut facts);
    }
    match body {
        FunctionLikeBody::Statements(statements, _) => {
            path.statements(statements, &mut facts);
        }
        FunctionLikeBody::Expression(expression) | FunctionLikeBody::ExpressionStatement(expression) => {
            path.expression(expression, &mut facts);
        }
        // A law states what its code is given, and Lean reads it.
        FunctionLikeBody::Law(_) => {}
    }
}

/// Refuses a `when` that is no `bool`, that names what a caller of its method can't reach, or that an override writes.
pub(crate) fn check_condition<'arena>(
    context: &mut Context<'_, 'arena>,
    artifacts: &AnalysisArtifacts,
    class: &ClassLikeMetadata,
    method: &FunctionLikeMetadata,
    condition: &Expression<'arena>,
) {
    if let Some(found) = artifacts.get_expression_type(condition)
        && !found.is_bool()
        && !found.is_never()
    {
        let written = quoted_source(context, condition.span());
        let r#type = display_sharp_type(context, found);
        context.collector.report_with_code(
            IssueCode::InvalidCondition,
            Issue::error(format!("A `when` is a `bool`, and `{written}` is an `{type}`."))
                .with_annotation(Annotation::primary(condition.span()).with_message("Written here.")),
        );
    }

    let name = written_member(context, class.name, method.name);
    let overridden = class
        .overridden_method_ids
        .get(&class.method_key(method.name))
        .and_then(|parents| parents.first())
        .filter(|_| method.name != word(b"__construct"));
    if let Some(parent) = overridden {
        let parent = written_member(context, parent.get_class_name(), method.name);
        context.collector.report_with_code(
            IssueCode::InvalidCondition,
            Issue::error(format!("`{name}` overrides `{parent}`, so it writes no `when` of its own."))
                .with_annotation(Annotation::primary(condition.span()).with_message("Written here."))
                .with_help(format!("Write the `when` on `{parent}`, which `{name}` then takes.")),
        );
    }

    let needs = method.method_metadata.as_ref().map_or(Visibility::Public, |method| method.visibility);
    let mut hidden = Vec::new();
    unreachable_members(context, artifacts, needs, Node::Expression(condition), &mut hidden);
    for (member, visibility, span) in hidden {
        context.collector.report_with_code(
            IssueCode::InvalidCondition,
            Issue::error(format!(
                "`{name}`'s `when` names `{member}`, which is {visibility}, and a caller of `{name}` can't reach it."
            ))
            .with_annotation(Annotation::primary(span).with_message("Named here."))
            .with_help(format!("Name only what every caller of `{name}` can reach.")),
        );
    }
}

/// `Class.member`, as a message writes a method.
fn written_member(context: &Context<'_, '_>, class: Word, member: Word) -> String {
    let original = context.codebase.get_class_like(class).map_or(class, |class| class.original_name);
    let member = context.codebase.get_method(class, member).map_or(member, |method| method.original_name);

    display_sharp_member(display_class_like_name(context, original), member)
}

/// How many places a visibility is reached from.
fn reach(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public => 2,
        Visibility::Protected => 1,
        Visibility::Private => 0,
    }
}

/// Collects each member `node` names that fewer places reach than `needs`.
fn unreachable_members(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    needs: Visibility,
    node: Node<'_, '_>,
    hidden: &mut Vec<(String, &'static str, Span)>,
) {
    let found = match node {
        Node::Expression(Expression::Access(Access::Property(access))) => {
            let ClassLikeMemberSelector::Identifier(member) = &access.property else {
                return;
            };
            let object = match access.object {
                Expression::ConstantAccess(object)
                    if matches!(context.resolved_names.binding(&object.name), Some(Binding::Class)) =>
                {
                    Some(word(context.resolved_names.get(&object.name)))
                }
                object => artifacts.get_expression_type(object).and_then(class_of),
            };
            object
                .and_then(|object| {
                    let property = word([b"$", member.value].concat());
                    context
                        .codebase
                        .get_declaring_property(object, property)
                        .map(|property| property.read_visibility)
                        .or_else(|| {
                            let constant =
                                context.codebase.get_class_like(object)?.constants.get(&word(member.value))?;

                            Some(constant.visibility)
                        })
                })
                .map(|visibility| (word(member.value), visibility, member.span()))
        }
        Node::Expression(expression @ Expression::Call(call)) => match artifacts.get_callees(expression).next() {
            Some(CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(of, method), .. }) => context
                .codebase
                .get_method(*of, *method)
                .and_then(|metadata| Some((metadata.original_name, metadata.method_metadata.as_ref()?.visibility)))
                .map(|(method, visibility)| (method, visibility, call.span())),
            _ => None,
        },
        _ => None,
    };
    if let Some((member, visibility, span)) = found
        && reach(visibility) < reach(needs)
    {
        let visibility = match visibility {
            Visibility::Private => "private",
            Visibility::Protected => "protected",
            Visibility::Public => "public",
        };
        hidden.push((member.to_string(), visibility, span));
    }

    node.visit_children(&mut |child| unreachable_members(context, artifacts, needs, child, hidden));
}

impl<'ast, 'arena: 'ast> Path<'_, '_, 'arena> {
    /// Reads `statements` in order, and returns whether the path runs past them.
    fn statements(&mut self, statements: &'ast [Statement<'arena>], facts: &mut Facts) -> bool {
        statements.iter().all(|statement| self.statement(statement, facts))
    }

    fn statement(&mut self, statement: &'ast Statement<'arena>, facts: &mut Facts) -> bool {
        match statement {
            Statement::Block(block) => self.statements(block.statements.as_slice(), facts),
            Statement::Expression(statement) => {
                self.expression(statement.expression, facts);

                !matches!(statement.expression, Expression::Throw(_))
                    && !self.artifacts.get_expression_type(statement.expression).is_some_and(|result| result.is_never())
            }
            Statement::Return(r#return) => {
                if let Some(value) = r#return.value {
                    self.expression(value, facts);
                }

                false
            }
            Statement::Break(_) | Statement::Continue(_) => false,
            Statement::LocalDeclaration(declaration) => {
                self.expression(declaration.value, facts);
                for name in declaration.target.names() {
                    let offset = name.span.start.offset;
                    facts.forget_local(offset);
                    if declaration.keyword.is_some_and(|keyword| keyword.value == b"const") {
                        self.constants.insert(offset);
                    }
                }
                if let [name] = declaration.target.names().as_slice() {
                    let value = self.term(declaration.value);
                    if is_plain(&value) {
                        facts.values.push((name.span.start.offset, value));
                    } else if !self.writes(&self.normal(&value)) {
                        let local = Term::Local { name: word(name.value), declaration: name.span.start.offset };
                        // A copy of a local or a property holds what was known of the value it copies.
                        if matches!(value, Term::Local { .. } | Term::Property { .. }) {
                            let copied: Vec<(Term, bool)> = facts
                                .known
                                .iter()
                                .filter(|(test, _)| test.holds(&mut |part| *part == value))
                                .map(|(test, holds)| {
                                    (test.replaced(&mut |part| (*part == value).then(|| local.clone())), *holds)
                                })
                                .collect();
                            facts.known.extend(copied);
                        }
                        // What it reads only, as the size of a list, it equals until one of them is written.
                        let same =
                            Term::Binary { operator: word(b"=="), left: Box::new(local), right: Box::new(value) };
                        facts.learn(&same, true);
                    }
                    // A written list holds the elements it is written with, until one of them is removed or added.
                    if let Some(size) = self.fixed_size(declaration.value)
                        && let Ok(size) = i64::try_from(size)
                    {
                        let local = Term::Local { name: word(name.value), declaration: name.span.start.offset };
                        let count = Term::Call {
                            object: Some(Box::new(local)),
                            class: None,
                            name: word(b"count"),
                            arguments: vec![],
                        };
                        facts.learn(
                            &Term::Binary {
                                operator: word(b"=="),
                                left: Box::new(count),
                                right: Box::new(Term::Int(size)),
                            },
                            true,
                        );
                    }
                }

                true
            }
            Statement::If(r#if) => {
                self.expression(r#if.condition, facts);
                let condition = self.term(r#if.condition);
                let IfBody::Statement(body) = &r#if.body else {
                    return true;
                };

                let mut branches = Vec::new();
                let mut rest = facts.clone();
                let mut then = rest.clone();
                then.learn(&condition, true);
                rest.learn(&condition, false);
                if self.statement(body.statement, &mut then) {
                    branches.push(then);
                }
                for clause in body.else_if_clauses.iter() {
                    self.expression(clause.condition, &mut rest);
                    let condition = self.term(clause.condition);
                    let mut then = rest.clone();
                    then.learn(&condition, true);
                    rest.learn(&condition, false);
                    if self.statement(clause.statement, &mut then) {
                        branches.push(then);
                    }
                }
                let falls = match &body.else_clause {
                    Some(clause) => self.statement(clause.statement, &mut rest),
                    None => true,
                };
                if falls {
                    branches.push(rest);
                }

                join(facts, branches)
            }
            Statement::While(r#while) => {
                let body = match &r#while.body {
                    WhileBody::Statement(body) => std::slice::from_ref(*body),
                    WhileBody::ColonDelimited(body) => body.statements.as_slice(),
                };
                self.repeated(Node::Statement(statement), facts);
                self.expression(r#while.condition, facts);
                let condition = self.term(r#while.condition);
                let mut inside = facts.clone();
                inside.learn(&condition, true);
                self.statements(body, &mut inside);
                if !leaves(body) {
                    facts.learn(&condition, false);
                }

                true
            }
            Statement::For(r#for) => {
                if let Some(declaration) = &r#for.declaration {
                    self.expression(declaration.value, facts);
                }
                for initialization in r#for.initializations.iter() {
                    self.expression(initialization, facts);
                }
                self.repeated(Node::Statement(statement), facts);
                let mut inside = facts.clone();
                if let Some(bound) = self.loop_bound(r#for) {
                    inside.learn(&bound, true);
                }
                for condition in r#for.conditions.iter() {
                    self.expression(condition, &mut inside);
                    let condition = self.term(condition);
                    inside.learn(&condition, true);
                }
                let body = match &r#for.body {
                    ForBody::Statement(body) => std::slice::from_ref(*body),
                    ForBody::ColonDelimited(body) => body.statements.as_slice(),
                };
                self.statements(body, &mut inside);
                for increment in r#for.increments.iter() {
                    self.expression(increment, &mut inside);
                }

                true
            }
            Statement::ForOf(for_of) => {
                self.expression(for_of.expression, facts);
                self.repeated(Node::Statement(statement), facts);
                let mut inside = facts.clone();
                self.statement(for_of.body, &mut inside);

                true
            }
            Statement::DoWhile(do_while) => {
                self.repeated(Node::Statement(statement), facts);
                let mut inside = facts.clone();
                if self.statement(do_while.statement, &mut inside) {
                    self.expression(do_while.condition, &mut inside);
                }

                true
            }
            Statement::Try(r#try) => {
                let mut tried = facts.clone();
                let mut branches = Vec::new();
                if self.statements(r#try.block.statements.as_slice(), &mut tried) {
                    branches.push(tried);
                }
                // A `catch` starts anywhere in the block, so it knows what no statement of the block writes.
                self.repeated(Node::Block(&r#try.block), facts);
                for clause in r#try.catch_clauses.iter() {
                    let mut caught = facts.clone();
                    if self.statements(clause.block.statements.as_slice(), &mut caught) {
                        branches.push(caught);
                    }
                }
                let falls = join(facts, branches);
                match &r#try.finally_clause {
                    Some(finally) => self.statements(finally.block.statements.as_slice(), facts) && falls,
                    None => falls,
                }
            }
            Statement::PatternMatch(r#match) => {
                self.expression(r#match.expression, facts);
                let subject = self.term(r#match.expression);
                self.arms(&subject, r#match.arms.iter(), facts)
            }
            statement => {
                self.parts(Node::Statement(statement), facts);

                true
            }
        }
    }

    fn arms(
        &mut self,
        subject: &Term,
        arms: impl Iterator<Item = &'ast PatternMatchArm<'arena>>,
        facts: &mut Facts,
    ) -> bool {
        let mut rest = facts.clone();
        let mut branches = Vec::new();
        let mut exhausted = false;
        for arm in arms {
            let mut taken = rest.clone();
            let body = match arm {
                PatternMatchArm::Pattern(arm) => {
                    let span = arm.pattern.span();
                    let pattern = word(
                        &self.context.source_file.sharp_source()[span.start.offset as usize..span.end.offset as usize],
                    );
                    let test = Term::Is { subject: Box::new(subject.clone()), pattern };
                    taken.learn(&test, true);
                    match &arm.guard {
                        Some(guard) => {
                            self.expression(guard.condition, &mut taken);
                            let condition = self.term(guard.condition);
                            taken.learn(&condition, true);
                        }
                        None => rest.learn(&test, false),
                    }

                    &arm.body
                }
                PatternMatchArm::Default(arm) => {
                    exhausted = true;

                    &arm.body
                }
            };
            let falls = match body {
                PatternMatchArmBody::Expression(value) => {
                    self.expression(value, &mut taken);

                    !matches!(value, Expression::Throw(_))
                }
                PatternMatchArmBody::Block(block) => self.statements(block.statements.as_slice(), &mut taken),
            };
            if falls {
                branches.push(taken);
            }
        }
        // Without `default` a `match` names every case, so what no arm takes never runs.
        let _ = exhausted;

        join(facts, branches)
    }

    /// Forgets what a loop or a `try` block writes, since its statements run after any of them.
    fn repeated(&mut self, node: Node<'ast, 'arena>, facts: &mut Facts) {
        match node {
            Node::Expression(Expression::Assignment(assignment)) => self.write(assignment.lhs, facts),
            Node::Expression(Expression::UnaryPrefix(unary)) if unary.operator.is_increment_or_decrement() => {
                self.write(unary.operand, facts);
            }
            Node::Expression(Expression::UnaryPostfix(unary)) => self.write(unary.operand, facts),
            Node::Expression(expression @ Expression::Call(call)) => self.ran(expression, call, facts),
            _ => {}
        }

        node.visit_children(&mut |child| self.repeated(child, facts));
    }

    /// Reads the expressions under `node` in order.
    fn parts(&mut self, node: Node<'ast, 'arena>, facts: &mut Facts) {
        node.visit_children(&mut |child| match child {
            Node::Expression(expression) => self.expression(expression, facts),
            Node::Statement(statement) => {
                self.statement(statement, facts);
            }
            child => self.parts(child, facts),
        });
    }

    fn expression(&mut self, expression: &'ast Expression<'arena>, facts: &mut Facts) {
        match expression {
            Expression::Binary(Binary { lhs, operator, rhs }) => {
                match (operator, lhs.unparenthesized()) {
                    // A `List` index never reads null, which its own rule refuses, so `??` reads no index here.
                    (BinaryOperator::NullCoalesce(_), Expression::ArrayAccess(_)) => {
                        self.parts(Node::Expression(lhs.unparenthesized()), facts);
                    }
                    _ => self.expression(lhs, facts),
                }
                let when_left = match operator {
                    BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => Some(true),
                    BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => Some(false),
                    BinaryOperator::NullCoalesce(_) => None,
                    _ => return self.expression(rhs, facts),
                };
                let mut right = facts.clone();
                if let Some(holds) = when_left {
                    let condition = self.term(lhs);
                    right.learn(&condition, holds);
                }
                self.expression(rhs, &mut right);
                facts.keep_shared(&right);
            }
            Expression::Conditional(conditional) => {
                self.expression(conditional.condition, facts);
                let condition = self.term(conditional.condition);
                let mut then = facts.clone();
                then.learn(&condition, true);
                let mut otherwise = facts.clone();
                otherwise.learn(&condition, false);
                if let Some(value) = conditional.then {
                    self.expression(value, &mut then);
                }
                self.expression(conditional.r#else, &mut otherwise);
                join(facts, vec![then, otherwise]);
            }
            Expression::PatternMatch(r#match) => {
                self.expression(r#match.expression, facts);
                let subject = self.term(r#match.expression);
                self.arms(&subject, r#match.arms.iter(), facts);
            }
            Expression::ArrayAccess(access) => {
                self.parts(Node::Expression(expression), facts);
                self.check_list_index(access, false, facts);
            }
            Expression::Assignment(assignment) => {
                self.parts(Node::Expression(assignment.lhs), facts);
                self.expression(assignment.rhs, facts);
                // `??=` reads the index first, which a `List` refuses as `??` does.
                if !matches!(assignment.operator, AssignmentOperator::Coalesce(_)) {
                    self.check_written_index(assignment.lhs, facts);
                }
                self.write(assignment.lhs, facts);
            }
            Expression::UnaryPrefix(unary) => {
                if unary.operator.is_increment_or_decrement() {
                    self.written_operand(unary.operand, facts);
                    self.write(unary.operand, facts);
                } else {
                    self.expression(unary.operand, facts);
                }
            }
            Expression::UnaryPostfix(unary) => {
                self.written_operand(unary.operand, facts);
                self.write(unary.operand, facts);
            }
            Expression::Call(call) => {
                self.parts(Node::Expression(expression), facts);
                self.check_call(expression, call, facts);
                self.ran(expression, call, facts);
            }
            Expression::Instantiation(instantiation) => {
                self.parts(Node::Expression(expression), facts);
                if let Some(class) = self.artifacts.get_expression_type(expression).and_then(class_of) {
                    let arguments = instantiation.argument_list.as_ref().map(|list| list.arguments.as_slice());
                    self.check(
                        class,
                        word(b"__construct"),
                        None,
                        arguments.unwrap_or_default(),
                        expression.span(),
                        facts,
                    );
                }
                facts.forget_mutable(self);
            }
            Expression::Access(Access::Property(access)) => {
                self.expression(access.object, facts);
                self.check_not_passed(access.object, &access.property, expression.span());
            }
            // A lambda runs later, so it knows what never changes.
            Expression::Closure(_) | Expression::ArrowFunction(_) => {
                let mut later = facts.clone();
                later.forget_mutable(self);
                later.known.retain(|(test, _)| {
                    !test.holds(&mut |term| {
                        matches!(term, Term::Local { declaration, .. } if !self.constants.contains(declaration))
                    })
                });
                later.values.retain(|(declaration, _)| self.constants.contains(declaration));
                self.parts(Node::Expression(expression), &mut later);
            }
            Expression::Yield(_) => {
                self.parts(Node::Expression(expression), facts);
                facts.forget_mutable(self);
            }
            _ => self.parts(Node::Expression(expression), facts),
        }
    }

    /// Forgets what a write to `target` changes.
    fn write(&mut self, target: &'ast Expression<'arena>, facts: &mut Facts) {
        self.write_keeping_sizes(target, facts, None);
    }

    /// Forgets what a write to `target` changes. A write to an element of a `List` gives the `List` the size it had, so
    /// a test that reads only the size of the local it reaches stays known, where `through_lists` says every index on
    /// the way reads a `List`. It is None for a target that is no index.
    fn write_keeping_sizes(
        &mut self,
        target: &'ast Expression<'arena>,
        facts: &mut Facts,
        through_lists: Option<bool>,
    ) {
        match target {
            Expression::ConstantAccess(access) => match self.context.resolved_names.binding(&access.name) {
                Some(Binding::Local(local)) => {
                    if through_lists == Some(true) {
                        facts.forget_local_keeping_sizes(local.declaration.start.offset, self);
                    } else {
                        facts.forget_local(local.declaration.start.offset);
                    }
                    if local.kind == LocalKind::Const {
                        self.constants.insert(local.declaration.start.offset);
                    }
                }
                _ => facts.forget_mutable(self),
            },
            Expression::ArrayAccess(access) => {
                let through_lists = self.is_list(access.array) && through_lists.unwrap_or(true);
                self.write_keeping_sizes(access.array, facts, Some(through_lists));
            }
            Expression::ArrayAppend(append) => self.write(append.array, facts),
            Expression::Parenthesized(parenthesized) => {
                self.write_keeping_sizes(parenthesized.expression, facts, through_lists);
            }
            // A write to an element of a `List` a property holds changes no size.
            _ if through_lists == Some(true) => facts.forget_mutable_keeping_sizes(self),
            _ => facts.forget_mutable(self),
        }
    }

    /// What a `for` loop that only its one step moves knows in its body: `i >= init` for a step up, `i <= init` for a
    /// step down, where the loop declares `i`, and neither `i` nor what `init` reads is written anywhere else in it.
    fn loop_bound(&mut self, r#for: &'ast For<'arena>) -> Option<Term> {
        let declaration = r#for.declaration.as_ref()?;
        let names = declaration.target.names();
        let [name] = names.as_slice() else {
            return None;
        };
        let offset = name.span.start.offset;
        let increments: Vec<&'ast Expression<'arena>> = r#for.increments.iter().copied().collect();
        let steps: Vec<(usize, bool)> = increments
            .iter()
            .enumerate()
            .filter_map(|(place, increment)| self.step(increment, offset).map(|up| (place, up)))
            .collect();
        let [(step, up)] = steps.as_slice() else {
            return None;
        };

        let init = self.term(declaration.value);
        if self.writes(&self.normal(&init)) {
            return None;
        }
        let local = Term::Local { name: word(name.value), declaration: offset };
        let operator = if *up { word(b">=") } else { word(b"<=") };
        let bound = Term::Binary { operator, left: Box::new(local), right: Box::new(init) };

        // The bound holds while nothing but the step writes what it names.
        let mut probe = Facts::default();
        probe.learn(&bound, true);
        for condition in r#for.conditions.iter() {
            self.repeated(Node::Expression(condition), &mut probe);
        }
        for (place, increment) in increments.iter().enumerate() {
            if place != *step {
                self.repeated(Node::Expression(increment), &mut probe);
            }
        }
        match &r#for.body {
            ForBody::Statement(body) => self.repeated(Node::Statement(body), &mut probe),
            ForBody::ColonDelimited(body) => {
                for statement in body.statements.iter() {
                    self.repeated(Node::Statement(statement), &mut probe);
                }
            }
        }

        probe.known.contains(&(bound.clone(), true)).then_some(bound)
    }

    /// Whether `increment` moves the local declared at `declaration` up (true) or down (false), and nothing else: `i++`,
    /// `++i`, `i += k`, `i--`, `--i` and `i -= k`, where `k` is a whole number that is not below zero.
    fn step(&mut self, increment: &'ast Expression<'arena>, declaration: u32) -> Option<bool> {
        let is_local = |target: &Expression<'_>| {
            matches!(target.unparenthesized(), Expression::ConstantAccess(access)
                if matches!(self.context.resolved_names.binding(&access.name),
                    Some(Binding::Local(local)) if local.declaration.start.offset == declaration))
        };
        match increment.unparenthesized() {
            Expression::UnaryPostfix(unary) if is_local(unary.operand) => {
                Some(matches!(unary.operator, UnaryPostfixOperator::PostIncrement(_)))
            }
            Expression::UnaryPrefix(unary) if is_local(unary.operand) => match unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => Some(true),
                UnaryPrefixOperator::PreDecrement(_) => Some(false),
                _ => None,
            },
            Expression::Assignment(assignment) if is_local(assignment.lhs) => {
                let up = match assignment.operator {
                    AssignmentOperator::Addition(_) => true,
                    AssignmentOperator::Subtraction(_) => false,
                    _ => return None,
                };

                matches!(self.term(assignment.rhs), Term::Int(by) if by >= 0).then_some(up)
            }
            _ => None,
        }
    }

    /// Whether `expression` is a `List` that is no tuple.
    fn is_list(&self, expression: &Expression<'_>) -> bool {
        self.artifacts.get_expression_type(expression).is_some_and(|found| {
            !found.types.is_empty()
                && found
                    .types
                    .iter()
                    .all(|atomic| matches!(atomic, TAtomic::Array(TArray::List(list)) if list.tuple_names.is_none()))
        })
    }

    /// Reads the operand of a write that reads it first, as `++` does, and refuses an index of a `List` it writes.
    fn written_operand(&mut self, operand: &'ast Expression<'arena>, facts: &mut Facts) {
        match operand.unparenthesized() {
            Expression::ArrayAccess(access) => {
                self.parts(Node::Expression(operand.unparenthesized()), facts);
                self.check_list_index(access, true, facts);
            }
            _ => self.expression(operand, facts),
        }
    }

    /// Refuses the write of an index of a `List` that the facts don't show in range.
    fn check_written_index(&mut self, target: &'ast Expression<'arena>, facts: &Facts) {
        if let Expression::ArrayAccess(access) = target.unparenthesized() {
            self.check_list_index(access, true, facts);
        }
    }

    /// Forgets what running `call` may change: nothing for a call that only reads.
    fn ran(&mut self, expression: &'ast Expression<'arena>, call: &'ast Call<'arena>, facts: &mut Facts) {
        let term = self.term(expression);
        if !self.writes(&self.normal(&term)) {
            return;
        }
        if self.runs_members_of_collections(expression, call) {
            // Such a call changes what it takes by reference, and nothing else.
            for passed in self.given_by_reference(expression, call) {
                match self.term(passed) {
                    Term::Property { name, .. } => facts.forget_property(self, name),
                    Term::Local { .. } => {}
                    // A change to an element of a `List` changes the size of that element and no other.
                    Term::Index { .. } => {
                        self.write_keeping_sizes(passed, facts, None);
                        facts.forget_element_sizes(self);
                    }
                    _ => facts.forget_mutable(self),
                }
                self.forget_local_passed(passed, facts);
            }

            return;
        }

        facts.forget_mutable(self);
        for passed in self.given_by_reference(expression, call) {
            self.forget_local_passed(passed, facts);
        }
    }

    /// Forgets what a call that gives `passed` a new value changes of the local it is.
    fn forget_local_passed(&self, passed: &'ast Expression<'arena>, facts: &mut Facts) {
        if let Expression::ConstantAccess(access) = passed
            && let Some(Binding::Local(local)) = self.context.resolved_names.binding(&access.name)
        {
            facts.forget_local(local.declaration.start.offset);
        }
    }

    /// Whether `call` runs only extension members, with no lambda passed for them to run: what such a call changes is
    /// what it takes by reference.
    fn runs_members_of_collections(&self, expression: &'ast Expression<'arena>, call: &'ast Call<'arena>) -> bool {
        let arguments = match call {
            Call::Method(call) => &call.argument_list,
            Call::NullSafeMethod(call) => &call.argument_list,
            _ => return false,
        };
        if arguments.arguments.iter().any(|argument| {
            matches!(argument.value().unparenthesized(), Expression::Closure(_) | Expression::ArrowFunction(_))
        }) {
            return false;
        }
        let mut callees = self.artifacts.get_callees(expression).peekable();
        callees.peek().is_some()
            && callees.all(|target| match target {
                CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } => self
                    .context
                    .codebase
                    .get_method(*class, *method)
                    .is_some_and(|method| method.flags.is_extension_method()),
                _ => false,
            })
    }

    /// What `call` passes to a `ref` parameter or receiver, which the call gives a new value: all it passes, where the
    /// call runs no method the codebase knows.
    fn given_by_reference(
        &self,
        expression: &'ast Expression<'arena>,
        call: &'ast Call<'arena>,
    ) -> Vec<&'ast Expression<'arena>> {
        let (object, arguments) = match call {
            Call::Method(call) => (Some(call.object), &call.argument_list),
            Call::NullSafeMethod(call) => (Some(call.object), &call.argument_list),
            Call::StaticMethod(call) => (None, &call.argument_list),
            Call::Function(call) => (None, &call.argument_list),
            Call::NullSafeFunction(call) => (None, &call.argument_list),
        };
        let arguments = arguments.arguments.iter().map(Argument::value);
        let methods: Vec<&FunctionLikeMetadata> = self
            .artifacts
            .get_callees(expression)
            .filter_map(|target| match target {
                CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), .. } => {
                    self.context.codebase.get_method(*class, *method)
                }
                _ => None,
            })
            .collect();
        if methods.is_empty() {
            return object.into_iter().chain(arguments).collect();
        }

        let by_reference = |method: &FunctionLikeMetadata, place: usize| {
            method.parameters.get(place).is_some_and(|parameter| parameter.flags.is_by_reference())
        };
        let extends = |method: &FunctionLikeMetadata| method.flags.is_extension_method();
        let mut given: Vec<_> = object
            .into_iter()
            .filter(|_| methods.iter().any(|method| extends(method) && by_reference(method, 0)))
            .collect();
        given.extend(arguments.enumerate().filter_map(|(place, argument)| {
            methods.iter().any(|method| by_reference(method, place + usize::from(extends(method)))).then_some(argument)
        }));

        given
    }

    fn check_call(&mut self, expression: &'ast Expression<'arena>, call: &'ast Call<'arena>, facts: &Facts) {
        let (object, arguments) = match call {
            Call::Method(call) => (Some(call.object), call.argument_list.arguments.as_slice()),
            Call::NullSafeMethod(call) => (Some(call.object), call.argument_list.arguments.as_slice()),
            Call::StaticMethod(call) => (None, call.argument_list.arguments.as_slice()),
            Call::Function(_) | Call::NullSafeFunction(_) => return,
        };
        let object = object.filter(|object| {
            !matches!(object, Expression::ConstantAccess(access)
                if matches!(self.context.resolved_names.binding(&access.name), Some(Binding::Class)))
        });

        let targets: Vec<(Word, Word)> = self
            .artifacts
            .get_callees(expression)
            .filter_map(|target| match target {
                CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Method(class, method), class: named } => {
                    Some((named.unwrap_or(*class), *method))
                }
                _ => None,
            })
            .collect();
        for (class, method) in targets {
            self.check(class, method, object, arguments, call.span(), facts);
        }
    }

    /// A method with a `when` is called, never passed, since nothing shows its `when` where the value is called.
    fn check_not_passed(
        &mut self,
        object: &'ast Expression<'arena>,
        member: &'ast ClassLikeMemberSelector<'arena>,
        span: Span,
    ) {
        let ClassLikeMemberSelector::Identifier(member) = member else {
            return;
        };
        let Some(class) = self.artifacts.get_expression_type(object).and_then(class_of) else {
            return;
        };
        let name = word(member.value);
        if self.context.codebase.get_property_type(class, word([b"$", member.value].concat())).is_some()
            || takes(self.context.codebase, class, name).is_empty()
        {
            return;
        }

        let written = self.source(span);
        let parameters = self
            .context
            .codebase
            .get_declaring_method(class, name)
            .map(|method| {
                method.parameters.iter().map(|parameter| bare(parameter.name.0)).collect::<Vec<_>>().join(", ")
            })
            .unwrap_or_default();
        self.context.collector.report_with_code(
            IssueCode::UnshownCondition,
            Issue::error(format!("`{written}` has a `when`, so it is called, never passed."))
                .with_annotation(Annotation::primary(span).with_message("Passed as a value here."))
                .with_help(format!("Call it in a lambda: ({parameters}) => {written}({parameters})")),
        );
    }

    /// The test or value `expression` writes, with the type of each of its parts.
    fn term(&mut self, expression: &Expression<'arena>) -> Term {
        let source = TermSource {
            names: self.context.resolved_names,
            code: self.context.source_file.sharp_source(),
            parameters: &[],
        };
        let term = source.term(expression);
        self.typed(&source, Node::Expression(expression));

        term
    }

    fn typed<'node>(&mut self, source: &TermSource<'_, 'arena>, node: Node<'node, 'arena>) {
        if let Node::Expression(expression) = node
            && let Some(found) = self.artifacts.get_rc_expression_type(expression)
        {
            self.types.insert(source.term(expression), Rc::clone(found));
        }

        node.visit_children(&mut |child| self.typed(source, child));
    }

    fn source(&self, span: Span) -> String {
        String::from_utf8_lossy(
            &self.context.source_file.sharp_source()[span.start.offset as usize..span.end.offset as usize],
        )
        .into_owned()
    }
}

impl Facts {
    fn learn(&mut self, test: &Term, holds: bool) {
        // A true `&&` and a false `||` each state both of their sides, and each side is forgotten alone.
        if let Term::Binary { operator, left, right } = test
            && (holds && operator.as_bytes() == b"&&" || !holds && operator.as_bytes() == b"||")
        {
            self.learn(left, holds);
            self.learn(right, holds);
        }
        self.known.push((test.clone(), holds));
    }

    fn forget_local(&mut self, declaration: u32) {
        let names = |term: &Term| matches!(term, Term::Local { declaration: named, .. } if *named == declaration);
        self.known.retain(|(test, _)| !test.holds(&mut |term| names(term)));
        self.values.retain(|(local, _)| *local != declaration);
    }

    /// Forgets what a write to an element of the `List` a local holds changes: each test that names the local, except
    /// those that only read its size.
    fn forget_local_keeping_sizes(&mut self, declaration: u32, path: &Path<'_, '_, '_>) {
        let names = |term: &Term| matches!(term, Term::Local { declaration: named, .. } if *named == declaration);
        self.known.retain(|(test, _)| {
            !path.normal(test).replaced(&mut |part| counts(part).then_some(Term::Int(0))).holds(&mut |term| names(term))
        });
        self.values.retain(|(local, _)| *local != declaration);
    }

    /// Forgets each test of what a write elsewhere, an `await` or a call may change.
    fn forget_mutable(&mut self, path: &Path<'_, '_, '_>) {
        self.known.retain(|(test, _)| !path.changes(&path.normal(test)));
    }

    /// Forgets each test that names the property `name` of any object.
    fn forget_property(&mut self, path: &Path<'_, '_, '_>, name: Word) {
        self.known.retain(|(test, _)| {
            !path.normal(test).holds(&mut |term| matches!(term, Term::Property { name: named, .. } if *named == name))
        });
    }

    /// Forgets each test of what a write to an element of a `List` may change, except those that only read sizes.
    fn forget_mutable_keeping_sizes(&mut self, path: &Path<'_, '_, '_>) {
        self.known.retain(|(test, _)| {
            !path.changes(&path.normal(test).replaced(&mut |part| counts(part).then_some(Term::Int(0))))
        });
    }

    /// Forgets each test that reads the size of an element of a `List`.
    fn forget_element_sizes(&mut self, path: &Path<'_, '_, '_>) {
        self.known.retain(|(test, _)| {
            !path.normal(test).holds(&mut |part| {
                counts(part)
                    && matches!(part, Term::Call { arguments, .. }
                        if arguments.iter().any(|argument| argument.holds(&mut |term| matches!(term, Term::Index { .. }))))
            })
        });
    }

    /// Keeps what `other` knows too.
    fn keep_shared(&mut self, other: &Facts) {
        self.known.retain(|fact| other.known.contains(fact));
        self.values.retain(|value| other.values.contains(value));
    }
}

/// Gives `facts` what every one of `branches` knows, and returns whether one of them runs on.
fn join(facts: &mut Facts, branches: Vec<Facts>) -> bool {
    let mut branches = branches.into_iter();
    let Some(mut joined) = branches.next() else {
        return false;
    };
    for branch in branches {
        joined.keep_shared(&branch);
    }
    *facts = joined;

    true
}

/// Whether a `break` in `body` may leave the loop it is in.
fn leaves(body: &[Statement<'_>]) -> bool {
    fn breaks(node: Node<'_, '_>) -> bool {
        if matches!(node, Node::Break(_)) {
            return true;
        }

        let mut found = false;
        node.visit_children(&mut |child| found |= breaks(child));

        found
    }

    body.iter().any(|statement| breaks(Node::Statement(statement)))
}

/// Whether `value` is a plain number, text or list.
fn is_plain(value: &Term) -> bool {
    match value {
        Term::Int(_) | Term::Literal(_) => true,
        Term::List(elements) => elements.iter().all(is_plain),
        _ => false,
    }
}

/// The class of a value of type `of`, if it is one class.
fn class_of(of: &TUnion) -> Option<Word> {
    let mut objects = of.types.iter().filter(|atomic| !matches!(atomic, TAtomic::Null));
    match (objects.next(), objects.next()) {
        (Some(TAtomic::Object(TObject::Named(named))), None) => Some(named.name),
        (Some(TAtomic::Object(TObject::Enum(r#enum))), None) => Some(r#enum.name),
        _ => None,
    }
}

/// Whether two types are the same kind of value an extension extends: both text, both `List`s, `Map`s or `Set`s.
fn same_kind(of: &TUnion, receiver: &TUnion) -> bool {
    let kind = |union: &TUnion| {
        union.types.first().map(|atomic| match atomic {
            TAtomic::Scalar(TScalar::String(_)) => 1,
            TAtomic::Array(TArray::List(_)) => 2,
            TAtomic::Array(TArray::Keyed(_)) => 3,
            TAtomic::Array(TArray::Set(_)) => 4,
            TAtomic::Scalar(TScalar::Integer(_)) => 5,
            _ => 0,
        })
    };

    kind(of).is_some_and(|found| found != 0 && Some(found) == kind(receiver))
}

fn bare(name: Word) -> String {
    let name = String::from_utf8_lossy(name.as_bytes()).into_owned();

    name.strip_prefix('$').unwrap_or(&name).to_string()
}

/// The method a call on an object of the class `class` runs, when `class` or an ancestor declares it.
fn declaring(context: &Context<'_, '_>, class: Word, method: Word) -> Option<MethodIdentifier> {
    let identifier = context.codebase.get_declaring_method_identifier(&MethodIdentifier::new(class, method));

    context
        .codebase
        .get_method(identifier.get_class_name(), identifier.get_method_name())
        .is_some()
        .then_some(identifier)
}

/// What a call passes, in the order of the parameters of `method`: the value an extension member is called on first,
/// then a named argument in its parameter's place, and a parameter left out as its default, when that is a plain value.
fn passed<'ast, 'arena>(
    method: &FunctionLikeMetadata,
    object: Option<&'ast Expression<'arena>>,
    arguments: &'ast [Argument<'arena>],
) -> Vec<Option<&'ast Expression<'arena>>> {
    let mut passed: Vec<Option<&Expression<'_>>> = vec![None; method.parameters.len().max(arguments.len())];
    let receiver = object.filter(|_| method.flags.is_extension_method());
    if let (Some(receiver), Some(slot)) = (receiver, passed.first_mut()) {
        *slot = Some(receiver);
    }
    for (place, argument) in arguments.iter().enumerate() {
        let place = match argument {
            Argument::Positional(argument) if argument.ellipsis.is_none() => {
                Some(place + usize::from(receiver.is_some()))
            }
            Argument::Positional(_) => break,
            Argument::Named(argument) => {
                method.parameters.iter().position(|parameter| bare(parameter.name.0).as_bytes() == argument.name.value)
            }
        };
        if let Some(place) = place
            && let Some(slot) = passed.get_mut(place)
        {
            *slot = Some(argument.value());
        }
    }

    passed
}
