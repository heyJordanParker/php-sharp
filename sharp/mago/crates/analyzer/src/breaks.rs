//! The breaks `sharp test --break` makes: each leaves one part of a statement out, or moves one edge by one.
//!
//! A break is an edit of the checked source tree, so whatever compiles and runs it never knows. Only the bodies of
//! methods and functions are broken, never a law.

use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Block;
use mago_syntax::cst::Conditional;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Hint;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::MethodExpressionBody;
use mago_syntax::cst::Node;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::PatternMatch;
use mago_syntax::cst::PatternMatchArm;
use mago_syntax::cst::PatternMatchArmBody;
use mago_syntax::cst::Program;
use mago_syntax::cst::Statement;

/// One break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Break {
    /// The statement it breaks, which is named once however many of its breaks nobody noticed.
    pub statement: Span,
    /// Each part of the source it replaces, and what with.
    pub edits: Vec<(Span, String)>,
    /// The part as the source has it.
    pub from: String,
    /// The part as the break leaves it, empty where the break leaves it out.
    pub to: String,
    /// The body of the method or the function that holds the statement.
    pub body: Body,
}

/// The body of a method or a function, as a build of several breaks rewrites it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Body {
    /// The braces, or the arrow through the semicolon.
    pub whole: Span,
    /// The statements between the braces, or the expression after the arrow.
    pub inside: Span,
    /// The body is an expression, which the method returns or, without a return value, runs.
    pub arrow: Option<Arrow>,
}

/// What a method does with the expression after its arrow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Returns,
    Runs,
}

impl Break {
    /// `source` with this break in it.
    #[must_use]
    pub fn applied(&self, source: &[u8]) -> Vec<u8> {
        let mut broken = source[..self.body.inside.start.offset as usize].to_vec();
        broken.extend(self.inside(source));
        broken.extend_from_slice(&source[self.body.inside.end.offset as usize..]);
        broken
    }

    /// The inside of the body of `source` with this break in it.
    fn inside(&self, source: &[u8]) -> Vec<u8> {
        let start = self.body.inside.start.offset;
        let mut edits: Vec<&(Span, String)> = self.edits.iter().collect();
        // From the last edit back, so each span still says where its part is.
        edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start.offset));
        let mut inside = slice(source, self.body.inside).to_vec();
        for (span, with) in edits {
            inside.splice((span.start.offset - start) as usize..(span.end.offset - start) as usize, with.bytes());
        }
        inside
    }
}

/// `source` with every one of `breaks`, of which the one `picked` names is made while the program runs: a method with a
/// break runs its body with the break when `picked`, an expression, gives the break's number, and as written otherwise.
/// The breaks of one body stand next to each other in `breaks`, as [`breaks`] lists them.
#[must_use]
pub fn together(source: &[u8], breaks: &[(usize, &Break)], picked: &str) -> Vec<u8> {
    let mut built = source.to_vec();
    // From the last body back, so each span still says where its part is.
    for of_body in breaks.chunk_by(|(_, left), (_, right)| left.body == right.body).rev() {
        let body = of_body[0].1.body;
        let (lead, tail) = match body.arrow {
            Some(Arrow::Returns) => (" return ", "; "),
            Some(Arrow::Runs) => (" ", "; "),
            None => ("", ""),
        };
        let mut chosen = b"{ ".to_vec();
        for (number, broken) in of_body {
            chosen.extend(format!("if ({picked} == {number}) {{").bytes());
            let inside = broken.inside(source);
            // A method without a return value may run nothing at all.
            if !inside.is_empty() {
                chosen.extend_from_slice(lead.as_bytes());
                chosen.extend(inside);
                chosen.extend_from_slice(tail.as_bytes());
            }
            chosen.extend_from_slice(b"} else ");
        }
        chosen.push(b'{');
        chosen.extend_from_slice(lead.as_bytes());
        chosen.extend_from_slice(slice(source, body.inside));
        chosen.extend_from_slice(tail.as_bytes());
        chosen.extend_from_slice(b"} }");
        built.splice(body.whole.start.offset as usize..body.whole.end.offset as usize, chosen);
    }
    built
}

fn slice(source: &[u8], span: Span) -> &[u8] {
    &source[span.start.offset as usize..span.end.offset as usize]
}

/// Every break of `program`, whose text is `source`, in the order of the source. `keeps_type` says of a method call,
/// by its own span and its receiver's, whether it returns its receiver's type.
pub fn breaks(program: &Program<'_>, source: &[u8], keeps_type: &dyn Fn(Span, Span) -> bool) -> Vec<Break> {
    let mut breaker = Breaker { body: None, source, keeps_type, breaks: Vec::new() };
    breaker.declarations(Node::Program(program));
    breaker.breaks
}

struct Breaker<'run> {
    /// The body being broken.
    body: Option<Body>,
    source: &'run [u8],
    keeps_type: &'run dyn Fn(Span, Span) -> bool,
    breaks: Vec<Break>,
}

impl Breaker<'_> {
    /// Looks for the bodies that can be broken.
    fn declarations(&mut self, node: Node<'_, '_>) {
        match node {
            Node::Law(_) => {}
            Node::Method(method) => match &method.body {
                MethodBody::Concrete(block) => self.block(block),
                MethodBody::Expression(body) => self.arrow(method, body),
                MethodBody::Abstract(_) => {}
            },
            Node::Function(function) => self.block(&function.body),
            _ => node.visit_children(&mut |child| self.declarations(child)),
        }
    }

    /// The breaks of a block body's statements. Its last statement's `return` is no early one.
    fn block(&mut self, block: &Block<'_>) {
        let whole = block.span();
        let inside = Span::new(whole.file_id, block.left_brace.end, block.right_brace.start);
        self.body = Some(Body { whole, inside, arrow: None });
        let statements = block.statements.as_slice();
        let last = statements.last().map(HasSpan::span);
        for statement in statements {
            self.node(Node::Statement(statement), statement.span(), last);
        }
    }

    /// The breaks of an expression body, which is one statement. A constructor and a `void` method run it, and every
    /// other method returns it.
    fn arrow(&mut self, method: &Method<'_>, body: &MethodExpressionBody<'_>) {
        let whole = body.arrow.join(body.semicolon);
        let inside = body.expression.span();
        let runs = method.return_type_hint.as_ref().is_none_or(|hint| matches!(hint.hint, Hint::Void(_)));
        self.body = Some(Body { whole, inside, arrow: Some(if runs { Arrow::Runs } else { Arrow::Returns }) });
        if runs && matches!(body.expression, Expression::Assignment(_) | Expression::Call(_) | Expression::Throw(_)) {
            self.remove(whole, inside);
        }
        self.node(Node::Expression(body.expression), whole, None);
    }

    fn node(&mut self, node: Node<'_, '_>, statement: Span, last: Option<Span>) {
        let mut within = statement;
        match node {
            Node::Statement(found) => {
                within = found.span();
                self.statement(found, last);
            }
            Node::Conditional(conditional) => self.choice(conditional, within),
            Node::Binary(binary) => match binary.operator {
                operator
                    if operator.is_arithmetic()
                        || operator.is_concatenation()
                        || operator.is_logical()
                        || operator.is_null_coalesce() =>
                {
                    for side in [binary.lhs.span(), binary.rhs.span()] {
                        self.replace(within, binary.span(), self.text(side).to_owned());
                    }
                }
                BinaryOperator::LessThan(at) => self.edge(within, binary.span(), at, "<="),
                BinaryOperator::LessThanOrEqual(at) => self.edge(within, binary.span(), at, "<"),
                BinaryOperator::GreaterThan(at) => self.edge(within, binary.span(), at, ">="),
                BinaryOperator::GreaterThanOrEqual(at) => self.edge(within, binary.span(), at, ">"),
                _ => {}
            },
            Node::MethodCall(call) => self.receiver_alone(within, call.span(), call.object.span()),
            Node::NullSafeMethodCall(call) => self.receiver_alone(within, call.span(), call.object.span()),
            Node::PatternMatch(pattern_match) => self.arms(pattern_match, within),
            _ => {}
        }
        node.visit_children(&mut |child| self.node(child, within, last));
    }

    /// The breaks of a statement as a whole: its condition, or the statement left out.
    fn statement(&mut self, statement: &Statement<'_>, last: Option<Span>) {
        let span = statement.span();
        match statement {
            Statement::If(r#if) => {
                self.condition(span, r#if.condition, &["true", "false"]);
                if let IfBody::Statement(body) = &r#if.body {
                    for clause in body.else_if_clauses.iter() {
                        self.condition(span, clause.condition, &["true", "false"]);
                    }
                }
            }
            Statement::While(r#while) => self.condition(span, r#while.condition, &["false"]),
            Statement::Expression(found) => {
                if matches!(found.expression, Expression::Assignment(_) | Expression::Call(_) | Expression::Throw(_)) {
                    self.remove(span, span);
                }
            }
            Statement::Break(_) => self.remove(span, span),
            Statement::Return(_) if Some(span) != last => self.remove(span, span),
            _ => {}
        }
    }

    fn condition(&mut self, statement: Span, condition: &Expression<'_>, becomes: &[&str]) {
        for value in becomes {
            self.replace(statement, condition.span(), (*value).to_owned());
        }
    }

    /// A `?:` goes one way, then the other, and prints as the arm that changes.
    fn choice(&mut self, conditional: &Conditional<'_>, statement: Span) {
        let Some(then) = conditional.then else {
            return;
        };
        let (then, other) = (self.text(then.span()).to_owned(), self.text(conditional.r#else.span()).to_owned());
        for (value, from, to) in
            [("true", format!(": {other}"), format!(": {then}")), ("false", format!("? {then}"), format!("? {other}"))]
        {
            let edits = vec![(conditional.condition.span(), value.to_owned())];
            self.push(statement, edits, from, to);
        }
    }

    /// Each arm of a `match` gives what the next arm gives, and each arm that names several cases loses each of them
    /// once, to the next arm.
    fn arms(&mut self, pattern_match: &PatternMatch<'_>, statement: Span) {
        let arms: Vec<&PatternMatchArm<'_>> = pattern_match.arms.iter().collect();
        for (at, arm) in arms.iter().enumerate() {
            let next = arms[(at + 1) % arms.len()];
            if let (Some(body), Some(other)) = (expression_of(arm), expression_of(next)) {
                let (from, to) = (self.text(body).to_owned(), self.text(other).to_owned());
                if from != to {
                    let edits = vec![(body, to.clone())];
                    self.push(statement, edits, format!("=> {from}"), format!("=> {to}"));
                }
            }
            if let PatternMatchArm::Pattern(arm) = arm {
                self.cases(statement, arm.pattern, next);
            }
        }
    }

    /// The breaks that each move one case of an arm that names several to the next arm.
    fn cases(&mut self, statement: Span, pattern: &Pattern<'_>, next: &PatternMatchArm<'_>) {
        let cases = cases_of(pattern);
        if cases.len() < 2 {
            return;
        }
        for moved in 0..cases.len() {
            let kept: Vec<&str> =
                cases.iter().enumerate().filter(|(at, _)| *at != moved).map(|(_, case)| self.text(*case)).collect();
            let kept = kept.join(" or ");
            let mut edits = vec![(pattern.span(), kept.clone())];
            // A `default` arm takes the case no other arm names.
            if let PatternMatchArm::Pattern(next) = next {
                let taken = next.pattern.span();
                edits.push((taken, format!("{} or {}", self.text(taken), self.text(cases[moved]))));
            }
            let from = self.text(pattern.span()).to_owned();
            self.push(statement, edits, from, kept);
        }
    }

    fn receiver_alone(&mut self, statement: Span, call: Span, receiver: Span) {
        if (self.keeps_type)(call, receiver) {
            self.replace(statement, call, self.text(receiver).to_owned());
        }
    }

    fn edge(&mut self, statement: Span, comparison: Span, operator: Span, becomes: &str) {
        let before = &self.source[comparison.start.offset as usize..operator.start.offset as usize];
        let after = &self.source[operator.end.offset as usize..comparison.end.offset as usize];
        let to = String::from_utf8_lossy(&[before, becomes.as_bytes(), after].concat()).into_owned();
        let from = self.text(comparison).to_owned();
        self.push(statement, vec![(operator, becomes.to_owned())], from, to);
    }

    fn replace(&mut self, statement: Span, part: Span, with: String) {
        let from = self.text(part).to_owned();
        self.push(statement, vec![(part, with.clone())], from, with);
    }

    /// The statement left out. An empty statement stands where it was, as an `if` needs one.
    fn remove(&mut self, statement: Span, part: Span) {
        let from = self.text(part).to_owned();
        self.push(statement, vec![(part, String::new())], from, String::new());
    }

    fn push(&mut self, statement: Span, edits: Vec<(Span, String)>, from: String, to: String) {
        if let Some(body) = self.body {
            self.breaks.push(Break { statement, edits, from, to, body });
        }
    }

    fn text(&self, span: Span) -> &str {
        std::str::from_utf8(&self.source[span.start.offset as usize..span.end.offset as usize]).unwrap_or_default()
    }
}

/// The value an arm gives, when it gives one without a block.
fn expression_of(arm: &PatternMatchArm<'_>) -> Option<Span> {
    let body = match arm {
        PatternMatchArm::Pattern(arm) => &arm.body,
        PatternMatchArm::Default(arm) => &arm.body,
    };
    match body {
        PatternMatchArmBody::Expression(expression) => Some(expression.span()),
        PatternMatchArmBody::Block(_) => None,
    }
}

/// The cases a pattern names, joined by `or`.
fn cases_of(pattern: &Pattern<'_>) -> Vec<Span> {
    match pattern {
        Pattern::Binary(binary) if binary.operator.value.eq_ignore_ascii_case(b"or") => {
            let mut cases = cases_of(binary.left);
            cases.extend(cases_of(binary.right));
            cases
        }
        _ => vec![pattern.span()],
    }
}
