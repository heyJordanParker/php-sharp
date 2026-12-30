//! The lazy operations of an `Iterable`, spec section 12. A chain of them that a loop or a `toList` reads is one loop
//! over what the chain starts from.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use super::function_of;
use crate::mir;
use crate::mir::Local;
use crate::mir::Statement;
use crate::mir::Type;

/// One operation of a chain, over what `argument` gives: its function, or how many elements `take` still gives.
#[derive(Debug, Clone, Copy)]
enum Stage {
    Filter(Type),
    /// The type of what the function gives.
    Map(Type, Type),
    Take,
}

impl Stage {
    /// The type of the operation's argument.
    fn argument(self) -> Type {
        match self {
            Stage::Filter(function) | Stage::Map(function, _) => function,
            Stage::Take => Type::Int,
        }
    }
}

/// The operations written after one `Iterable`, the first one first.
#[derive(Debug)]
pub(super) struct Chain {
    source: mir::Expression,
    /// The type of the elements of the source.
    element: Type,
    stages: Vec<(Stage, mir::Expression)>,
}

impl Chain {
    /// The type of the elements the chain gives.
    pub(super) fn gives(&self) -> Type {
        self.stages.iter().fold(self.element, |element, (stage, _)| match stage {
            Stage::Map(_, given) => *given,
            Stage::Filter(_) | Stage::Take => element,
        })
    }

    /// Works out the source and each argument in the order they are written, then runs `turn` for each element the
    /// chain gives, which the local `given` holds. The source is read no further than the last element `take` gives.
    pub(super) fn read(
        self,
        given: Local,
        turn: Vec<Statement>,
        temporary: &mut dyn FnMut(Type) -> Local,
    ) -> Vec<Statement> {
        let read = |local| Box::new(mir::Expression::Local(local));
        let each = temporary(Type::Async);
        let mut written = vec![Statement::Set(each, self.source)];
        let mut held = temporary(self.element);
        let mut body = vec![Statement::Set(held, mir::Expression::Current(each, self.element))];
        let mut left = Vec::new();
        for (stage, argument) in self.stages {
            let taken = temporary(stage.argument());
            written.push(Statement::Set(taken, argument));
            match stage {
                Stage::Filter(_) => {
                    let keeps = mir::Expression::Invoke(0, Some(Type::Bool), vec![*read(taken), *read(held)]);
                    body.push(Statement::If {
                        condition: mir::Expression::Unary(mir::Unary::Not, Box::new(keeps)),
                        then: vec![Statement::Continue(0)],
                        otherwise: Vec::new(),
                    });
                }
                Stage::Map(_, result) => {
                    let made = mir::Expression::Invoke(0, Some(result), vec![*read(taken), *read(held)]);
                    held = temporary(result);
                    body.push(Statement::Set(held, made));
                }
                Stage::Take => {
                    let one = Box::new(mir::Expression::Int(1));
                    let fewer = mir::Expression::Binary(mir::Binary::Subtract, Type::Int, read(taken), one);
                    body.push(Statement::Set(taken, fewer));
                    left.push(taken);
                }
            }
        }
        body.push(Statement::Set(given, *read(held)));
        body.extend(turn);
        // Whether each `take` still gives an element.
        let goes_on = left
            .into_iter()
            .map(|count| {
                let none = Box::new(mir::Expression::Int(0));

                mir::Expression::Binary(mir::Binary::Greater, Type::Int, read(count), none)
            })
            .reduce(|one, other| mir::Expression::And(Box::new(one), Box::new(other)));
        let guarded = |statement| match &goes_on {
            Some(condition) => {
                Statement::If { condition: condition.clone(), then: vec![statement], otherwise: Vec::new() }
            }
            None => statement,
        };
        let (start, resume) = (guarded(Statement::Start(each)), guarded(Statement::Resume(each)));
        let valid = mir::Expression::Valid(each);
        let condition = match goes_on {
            Some(condition) => mir::Expression::And(Box::new(condition), Box::new(valid)),
            None => valid,
        };
        written.push(Statement::Try {
            body: vec![start, Statement::Loop { condition, body, step: vec![resume], test_first: true }],
            catches: Vec::new(),
            finally: vec![Statement::Set(each, mir::Expression::Null(Type::Async))],
        });

        written
    }
}

/// The `count` of a `take`, which throws where it is below 0.
fn counted(body: &mut Body<'_>, count: mir::Expression) -> mir::Expression {
    if matches!(count, mir::Expression::Int(0..)) {
        return count;
    }
    let held = body.temporary(Type::Int);
    let message =
        b"Sharp\\Internal\\Sequence::take(): Argument #1 ($count) must be greater than or equal to 0".to_vec();
    let exception = mir::Expression::Exception(mir::Exception::Argument, Box::new(mir::Expression::Text(message)));
    let kept = Box::new(mir::Expression::Assign(held, Box::new(count)));

    mir::Expression::Conditional(
        Box::new(mir::Expression::Binary(mir::Binary::Less, Type::Int, kept, Box::new(mir::Expression::Int(0)))),
        Box::new(mir::Expression::Throw(Box::new(exception), Type::Int)),
        Box::new(mir::Expression::Local(held)),
    )
}

impl<'program> Front<'program, '_> {
    /// The call of a lazy operation `expression` writes: its object, its name and its arguments.
    fn lazy_call<'found>(
        &self,
        expression: &'found Expression<'program>,
    ) -> Option<(&'found Expression<'program>, &'program [u8], &'found [Argument<'program>])> {
        let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
            return None;
        };
        let ClassLikeMemberSelector::Identifier(name) = &call.method else {
            return None;
        };
        let target = self.checked.types().call_target(expression.unparenthesized())?;

        target
            .class
            .as_bytes()
            .eq_ignore_ascii_case(b"Sharp\\IterableMembers")
            .then(|| (call.object, name.value, call.argument_list.arguments.as_slice()))
    }

    /// The chain of lazy operations `expression` ends, or none where it is no lazy operation.
    pub(super) fn chain(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<Option<Chain>, Unsupported> {
        let Some((object, name, [Argument::Positional(argument)])) = self.lazy_call(expression) else {
            return Ok(None);
        };
        let Some(mut chain) = self.chain_from(body, object)? else {
            return Ok(None);
        };
        if name == b"take" {
            let count = self.expression_as(body, argument.value, Some(Type::Int))?;
            chain.stages.push((Stage::Take, counted(body, count)));

            return Ok(Some(chain));
        }
        let function = self.type_of(body, argument.value)?;
        let Some((parameters, Some(given))) = function_of(function) else {
            return self.refuse(expression, "A lazy operation with a function of this type");
        };
        let stage = match name {
            b"filter" if given == Type::Bool => Stage::Filter(function),
            b"map" => Stage::Map(function, given),
            _ => return self.refuse(expression, "This lazy operation"),
        };
        if parameters != [chain.gives()] {
            return self.refuse(expression, "A lazy operation with a function of other values than the elements");
        }
        chain.stages.push((stage, self.expression(body, argument.value)?));

        Ok(Some(chain))
    }

    /// The chain `object` ends, or the one with no operation that reads the `Iterable` it is.
    fn chain_from(&self, body: &mut Body<'_>, object: &Expression<'program>) -> Result<Option<Chain>, Unsupported> {
        if let Some(chain) = self.chain(body, object)? {
            return Ok(Some(chain));
        }

        Ok(self.iterable(body, object)?.map(|(element, source)| Chain { source, element, stages: Vec::new() }))
    }

    /// The `List` a `toList` of an `Iterable` gives, or none where `expression` is another call.
    pub(super) fn listed_chain(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        let Some((object, b"toList", [])) = self.lazy_call(expression) else {
            return Ok(None);
        };
        let Some(chain) = self.chain_from(body, object)? else {
            return Ok(None);
        };
        let whole = chain.gives();
        if !matches!(self.value_of(body, expression), Some(Concrete::List(element))
            if !matches!(*element, Concrete::Nullable(_)) && element.kind() == whole)
        {
            return self.refuse(expression, "A `toList` of these values");
        }
        let Chain { source, element, stages } = chain;
        // The function takes the source, then each operation's argument.
        let mut locals = vec![Type::Async];
        let mut values = vec![source];
        let mut taken = Vec::new();
        for (stage, argument) in stages {
            taken.push((stage, mir::Expression::Local(Local(locals.len()))));
            locals.push(stage.argument());
            values.push(argument);
        }
        let chain = Chain { source: mir::Expression::Local(Local(0)), element, stages: taken };
        let mut temporary = |kind| {
            locals.push(kind);

            Local(locals.len() - 1)
        };
        let list = Type::List(whole.element());
        let (result, held) = (temporary(list), temporary(whole));
        let gather = Statement::Append(mir::Place::Local(result), mir::Expression::Local(held));
        let mut written = vec![Statement::Set(result, mir::Expression::List(whole.element(), Vec::new()))];
        written.append(&mut chain.read(held, vec![gather], &mut temporary));
        written.push(Statement::Return(Some(mir::Expression::Local(result))));
        let function = body.tables.written("toList", values.len(), locals, list, written);

        Ok(Some(mir::Expression::Call(function, values)))
    }
}
