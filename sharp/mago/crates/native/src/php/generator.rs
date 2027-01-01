//! A text's `yield`, which makes the function around it give a `Generator`.

use mago_hash::HashSet;

use mago_syntax::cst::Argument;
use mago_syntax::cst::ArrayAccess;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::Method;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;
use mago_syntax::cst::Variable;
use mago_syntax::cst::Yield;

use super::Body;
use super::Front;
use super::Kind;
use super::Value;
use super::boxed;
use super::reference;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the function whose code this is holds a `yield` of its own, and not only one of a function written in it.
pub(super) fn yields(node: Node<'_, '_>) -> bool {
    match node {
        Node::Yield(_) => true,
        Node::Closure(_) | Node::ArrowFunction(_) | Node::Function(_) | Node::AnonymousClass(_) => false,
        _ => {
            let mut found = false;
            node.visit_children(&mut |child| found |= yields(child));

            found
        }
    }
}

impl Front<'_> {
    /// A compiled method with `yield`: a call runs nothing, and gives a `Generator` of the method's body, which is a
    /// method of its own.
    pub(super) fn generator(
        &mut self,
        class: usize,
        name: &[u8],
        method: &Method<'_>,
        body: Body,
        parameters: usize,
        returns: Option<Kind>,
    ) -> Result<mir::Function, Unsupported> {
        if method.parameter_list.parameters.iter().any(|parameter| parameter.ampersand.is_some()) {
            return self.refuse(method, "A method with `yield` that takes a variable by reference");
        }
        let hidden = [super::YIELDS, self.classes[class].full, b"\x03", name].concat();
        self.function_of(class, &hidden);
        (self.runs_text, self.raises) = (true, true);
        let instance = parameters > method.parameter_list.parameters.len();
        let taken = |at: usize| {
            let kind = body.locals.get(at).copied().unwrap_or(Type::Mixed);
            let value = mir::Expression::Local(mir::Local(at));

            if kind == Type::Mixed { value } else { boxed(kind, value) }
        };
        let holder = if instance {
            taken(0)
        } else {
            boxed(Type::Text, mir::Expression::Text(self.classes[class].full.to_vec()))
        };
        let callee = vec![mir::Item::Next(holder), mir::Item::Next(boxed(Type::Text, mir::Expression::Text(hidden)))];
        let variadic = method.parameter_list.parameters.iter().position(|parameter| parameter.ellipsis.is_some());
        let first = usize::from(instance);
        let passed = (first..parameters).map(|at| {
            if variadic == Some(at - first) { mir::Item::Spread(taken(at)) } else { mir::Item::Next(taken(at)) }
        });
        let passed = vec![
            boxed(Type::Array, mir::Expression::ArrayOf(callee)),
            boxed(Type::Array, mir::Expression::ArrayOf(passed.collect())),
        ];
        let made = mir::Expression::Runtime("sharp_generator", Type::Mixed, passed);
        let returned = vec![mir::Statement::Return(Some(made))];

        Ok(self.written(class, name, parameters, body, returns, returned))
    }

    pub(super) fn yielded(&mut self, body: &mut Body, yielded: &Yield<'_>) -> Result<Value, Unsupported> {
        let suspends = body.suspends;
        let (symbol, parts): (_, [Option<&Expression<'_>>; 2]) = match yielded {
            Yield::Value(one) => (if suspends { "sharp_suspend" } else { "sharp_yield" }, [None, one.value]),
            Yield::Pair(pair) => {
                let symbol = if suspends { "sharp_suspend_pair" } else { "sharp_yield" };

                (symbol, [Some(pair.key), Some(pair.value)])
            }
            Yield::From(from) => {
                (if suspends { "sharp_suspend_from" } else { "sharp_yield_from" }, [None, Some(from.iterator)])
            }
            Yield::Spread(_) => return self.refuse(yielded, "A `yield` that spreads"),
        };
        let [key, value] = parts;
        let key = key.map(|key| self.value_of(body, key, Type::Mixed)).transpose()?;
        let value = match value {
            _ if body.yields_reference && matches!(yielded, Yield::From(_)) => {
                return self.refuse(yielded, "Fatal error: Cannot use \"yield from\" inside a by-reference generator");
            }
            Some(value) if body.yields_reference => self.given_reference(body, value)?,
            Some(value) => self.value_of(body, value, Type::Mixed)?,
            None if body.yields_reference => shared(mir::Expression::Null(Type::Mixed)),
            None => mir::Expression::Null(Type::Mixed),
        };
        let passed = key.into_iter().chain([value]).collect();

        Ok((mir::Expression::Runtime(symbol, Type::Mixed, passed), Type::Mixed))
    }

    /// The shared value a `yield` of a generator declared with `&` gives: that of the variable or of the function's
    /// result, and for a value that has none, one of its own, after PHP's notice.
    fn given_reference(&mut self, body: &mut Body, given: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        if let Expression::Variable(Variable::Direct(one)) = given
            && let Some(&holder) = body.shared.get(one.name)
        {
            body.set.insert(one.name.to_vec());

            return Ok(boxed(Type::Object, mir::Expression::Local(holder)));
        }
        if self.refers(given) {
            self.reference_call = true;
            let (taken, _) = self.value(body, given)?;

            return Ok(boxed(Type::Object, taken));
        }
        let held = matches!(
            given,
            Expression::Variable(_)
                | Expression::Access(_)
                | Expression::ArrayAccess(_)
                | Expression::Call(Call::Method(_) | Call::StaticMethod(_))
        );
        if held && self.script {
            return self.refuse(given, "A reference of this form");
        }
        let value = self.value_of(body, given, Type::Mixed)?;
        // A compiled method gives what it has no reference to by value, with no notice of a form it does not take yet.
        if held {
            return Ok(shared(value));
        }
        let file = boxed(Type::Text, mir::Expression::Text(self.file.as_bytes().to_vec()));
        let line = boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(given))));

        Ok(shared(mir::Expression::Runtime("sharp_unreferenced", Type::Mixed, vec![value, file, line])))
    }

    /// The function of the text declared with `&` that the expression calls, where it calls one.
    pub(super) fn refers(&self, expression: &Expression<'_>) -> bool {
        let Expression::Call(Call::Function(call)) = expression else {
            return false;
        };
        let Expression::Identifier(name) = call.function else {
            return false;
        };

        self.script
            && self
                .functions
                .iter()
                .any(|one| one.ampersand.is_some() && one.name.value.eq_ignore_ascii_case(name.value()))
    }

    /// The variables the statements pass by reference to a function of the text that keeps the reference past the
    /// call: one with `yield`, or one declared with `&`.
    pub(super) fn lent(&self, statements: &[Statement<'_>]) -> Vec<Vec<u8>> {
        let mut found = Vec::new();
        for statement in statements {
            self.collect_lent(Node::Statement(statement), &mut found);
        }

        found
    }

    fn collect_lent(&self, node: Node<'_, '_>, found: &mut Vec<Vec<u8>>) {
        if matches!(node, Node::Closure(_) | Node::ArrowFunction(_) | Node::Function(_) | Node::AnonymousClass(_)) {
            return;
        }
        if let Node::FunctionCall(call) = node
            && let Expression::Identifier(name) = call.function
            && let Some(function) = self.functions.iter().find(|one| {
                one.name.value.eq_ignore_ascii_case(name.value())
                    && (one.ampersand.is_some()
                        || one.body.statements.iter().any(|statement| yields(Node::Statement(statement))))
            })
        {
            for (parameter, argument) in function.parameter_list.parameters.iter().zip(&call.argument_list.arguments) {
                if let Argument::Positional(passed) = argument
                    && let Expression::Variable(Variable::Direct(one)) = passed.value
                    && parameter.ampersand.is_some()
                    && !found.iter().any(|name| name == one.name)
                {
                    found.push(one.name.to_vec());
                }
            }
        }
        node.visit_children(&mut |child| self.collect_lent(child, found));
    }

    /// `yield $array[$key];` of a generator declared with `&`, which shares the entry and gives its shared value.
    pub(super) fn yield_entry(
        &mut self,
        body: &mut Body,
        key: Option<&Expression<'_>>,
        access: &ArrayAccess<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let mut ran = Vec::new();
        let key = key.map(|key| self.value_of(body, key, Type::Mixed)).transpose()?;
        let index = body.temporary((Type::Mixed, None));
        let read = self.value_of(body, access.index, Type::Mixed)?;
        ran.push(mir::Statement::Set(index, read));
        let holder = body.temporary((Type::Object, None));
        let share = |front: &mut Self, body: &mut Body, ran: &mut Vec<mir::Statement>| {
            let place = front.array_place(body, access.array)?;
            ran.push(mir::Statement::Set(holder, reference::entry_shared(body, place, index)));

            Ok(())
        };
        match access.array {
            Expression::Variable(Variable::Direct(array)) if body.shared.contains_key(array.name) => {
                self.with_shared(body, array.name, true, &mut ran, share)?;
            }
            _ => share(self, body, &mut ran)?,
        }
        let value = boxed(Type::Object, mir::Expression::Local(holder));
        let passed = key.into_iter().chain([value]).collect();
        ran.push(mir::Statement::Evaluate(mir::Expression::Runtime("sharp_yield", Type::Mixed, passed)));

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }

    /// What a turn of a loop by reference over a call does first where the call gives no generator: its variable comes
    /// to hold the entry's value, which nothing else names.
    pub(super) fn bound_value(
        &self,
        body: &mut Body,
        each: &Foreach<'_>,
        name: &[u8],
        value: mir::Local,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some(&holder) = body.shared.get(name) else {
            return self.refuse(each.expression, "A reference of this form");
        };
        body.set.insert(name.to_vec());

        Ok(vec![mir::Statement::Set(holder, shared(mir::Expression::Local(value)))])
    }

    /// What a turn of a loop by reference does first: over a generator its variable comes to hold what the
    /// generator yields by reference, and over anything else what `entry` binds it to.
    pub(super) fn bound_yield(
        &self,
        body: &mut Body,
        each: &Foreach<'_>,
        name: &[u8],
        walked: mir::Local,
        entry: Vec<mir::Statement>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let Some(&holder) = body.shared.get(name) else {
            return self.refuse(each.expression, "A reference of this form");
        };
        let yielded = body.temporary((Type::Mixed, None));
        let file = boxed(Type::Text, mir::Expression::Text(self.file.as_bytes().to_vec()));
        let line = boxed(Type::Int, mir::Expression::Int(i64::from(self.line_of(each.expression))));
        let passed = vec![mir::Expression::Local(walked), file, line];
        let asked = mir::Expression::Runtime("sharp_yielded", Type::Mixed, passed);
        let none = Box::new(mir::Expression::IsNull(Box::new(mir::Expression::Local(yielded))));

        Ok(vec![
            mir::Statement::Set(yielded, asked),
            mir::Statement::If {
                condition: mir::Expression::Unary(mir::Unary::Not, none),
                then: vec![mir::Statement::Set(holder, mir::Expression::Local(yielded))],
                otherwise: entry,
            },
        ])
    }
}

/// A new shared value of its own that holds the value.
fn shared(value: mir::Expression) -> mir::Expression {
    boxed(Type::Object, mir::Expression::Runtime("sharp_shared_new", Type::Object, vec![value]))
}

/// The key and the entry a `yield` gives, where it gives an entry of an array.
pub(super) fn yielded_entry<'tree, 'arena>(
    yielded: &'tree Yield<'arena>,
) -> Option<(Option<&'tree Expression<'arena>>, &'tree ArrayAccess<'arena>)> {
    let (key, value) = match yielded {
        Yield::Value(one) => (None, one.value?),
        Yield::Pair(pair) => (Some(pair.key), pair.value),
        _ => return None,
    };
    match value {
        Expression::ArrayAccess(access) => Some((key, access)),
        _ => None,
    }
}

/// The variables a generator declared with `&` yields, and a function declared with `&` returns.
pub(super) fn given_by_reference(statements: &[Statement<'_>]) -> HashSet<Vec<u8>> {
    let mut found = HashSet::default();
    for statement in statements {
        collect_given(Node::Statement(statement), &mut found);
    }

    found
}

fn collect_given(node: Node<'_, '_>, found: &mut HashSet<Vec<u8>>) {
    let given = match node {
        Node::Yield(Yield::Value(one)) => one.value,
        Node::Yield(Yield::Pair(pair)) => Some(pair.value),
        Node::Return(statement) => statement.value,
        Node::Closure(_) | Node::ArrowFunction(_) | Node::Function(_) | Node::AnonymousClass(_) => return,
        _ => None,
    };
    if let Some(Expression::Variable(Variable::Direct(one))) = given {
        found.insert(one.name.to_vec());
    }
    node.visit_children(&mut |child| collect_given(child, found));
}
