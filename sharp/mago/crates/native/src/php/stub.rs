//! What stands for a part of a function that is not compiled yet: a throw where that part runs. The rest of the function
//! does what it says, so a call that takes another way through it runs to its end.

use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::Enclosing;
use super::Front;
use super::Unsupported;
use super::Value;
use super::body_of;
use super::constant;
use super::lambda;
use super::visit_code;
use crate::mir;
use crate::mir::Type;

/// What the front held before a part was written, which it holds again once the part is refused.
struct Before {
    body: Body,
    place: (usize, usize),
    bound: usize,
    enclosing: Enclosing,
    reading: usize,
    called: usize,
    lambdas: usize,
    known: usize,
}

/// Whether the statement holds a label, which a `goto` elsewhere reaches.
fn holds_label(node: Node<'_, '_>) -> bool {
    let mut holds = matches!(node, Node::Statement(Statement::Label(_)));
    visit_code(node, &mut |child| holds = holds || holds_label(child));

    holds
}

impl Front<'_> {
    /// The function with a throw in the place of each part that is not compiled yet, or none where what is refused is no
    /// part of its body.
    pub(super) fn stubbed(&mut self, class: usize, name: &[u8]) -> Option<mir::Function> {
        let declared = &self.classes[class];
        let separator: &[u8] = if declared.name.is_empty() { b"" } else { b"::" };
        self.stubbing = Some([declared.full, separator, body_of(name)].concat());
        let written = self.retyped(class, name);
        self.stubbing = None;

        written.ok()
    }

    /// What makes the function be written again when a part of it is refused.
    pub(super) fn known(&self) -> usize {
        self.widened.len() + self.unsettled.len() + self.kept.len()
    }

    /// Takes back what the functions written since reached. A value that is a function of its own stays with what it
    /// reaches, since a class may hold it already.
    pub(super) fn take_back(&mut self, called: usize, lambdas: usize) {
        if !self.called.iter().skip(called).any(|(_, name, _)| name.starts_with(constant::STANDING)) {
            self.called.truncate(called);
            self.lambdas.truncate(lambdas);
            self.closures.retain(|at, _| *at < called);
            return;
        }
        for at in called..self.called.len() {
            let (class, name, _) = &self.called[at];
            if self.closures.contains_key(&at) || !lambda::is_closure_class(&self.classes[*class]) {
                continue;
            }
            // The closure whose code was refused is made nowhere, so its functions never run.
            let name = [b"{refused}", name.as_slice(), at.to_string().as_bytes()].concat();
            let never = mir::Function {
                asynchronous: false,
                name,
                parameters: 0,
                locals: Vec::new(),
                returns: None,
                yields: None,
                body: vec![mir::Statement::Return(None)],
            };
            self.closures.insert(at, never);
            let function = mir::FunctionId(self.first + at);
            self.lambdas.retain(|lambda| lambda.invoke != function && lambda.body != Some(function));
        }
    }

    fn before(&self, body: &Body) -> Option<Before> {
        self.stubbing.as_ref()?;

        Some(Before {
            body: body.clone(),
            place: (self.class, self.text),
            bound: self.bound,
            enclosing: self.enclosing.clone(),
            reading: self.reading.len(),
            called: self.called.len(),
            lambdas: self.lambdas.len(),
            known: self.known(),
        })
    }

    /// The exception that stands for the part, or the refusal where writing the function again may compile it.
    fn thrown_instead(
        &mut self,
        body: &mut Body,
        before: Before,
        part: &impl HasSpan,
        unsupported: Unsupported,
    ) -> Result<mir::Expression, Unsupported> {
        let Some(shown) = self.stubbing.clone().filter(|_| self.known() == before.known) else {
            return Err(unsupported);
        };
        *body = before.body;
        self.enter(before.place);
        (self.bound, self.enclosing) = (before.bound, before.enclosing);
        (self.discarded, self.reference_call) = (false, false);
        self.reading.truncate(before.reading);
        self.take_back(before.called, before.lambdas);
        let message = [unsupported.construct.as_bytes(), b" is not compiled yet, in ", &shown, b"."].concat();
        let line = self.line_refused(&unsupported, part);

        self.error_made(b"Error", line, mir::Expression::Text(message))
    }

    /// The expression's value, or a throw where it is not compiled yet.
    pub(super) fn value(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        let Some(before) = self.before(body) else {
            return self.value_read(body, expression);
        };
        self.value_read(body, expression).or_else(|unsupported| {
            let thrown = self.thrown_instead(body, before, expression, unsupported)?;

            Ok((mir::Expression::Throw(Box::new(thrown), Type::Mixed), Type::Mixed))
        })
    }

    /// Writes the statement, or a throw where it is not compiled yet.
    pub(super) fn statement(
        &mut self,
        body: &mut Body,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let Some(before) = self.before(body).filter(|_| !holds_label(Node::Statement(statement))) else {
            return self.statement_written(body, statement, written);
        };
        let from = written.len();
        self.statement_written(body, statement, written).or_else(|unsupported| {
            let thrown = self.thrown_instead(body, before, statement, unsupported)?;
            written.truncate(from);
            written.push(mir::Statement::Throw(thrown));
            // Nothing past the throw reads a property the constructor has not set.
            body.unset.clear();

            Ok(())
        })
    }
}
