//! The members of an `Iterable`: `filter`, `map` and `take` give a paused body that reads the one they are called on, and
//! `toList` reads all of it.

use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Front;
use super::Tables;
use super::Unsupported;
use super::function_of;
use super::read_all;
use crate::mir;
use crate::mir::Type;

/// The members [`Front::iterable_member`] writes.
pub(super) const MEMBERS: [&[u8]; 4] = [b"filter", b"map", b"take", b"toList"];

const COUNT: &str = "Sharp\\Internal\\Sequence::take(): Argument #1 ($count) must be greater than or equal to 0";

impl<'program> Front<'program, '_> {
    /// The call of the member `name` on the paused body `source`, which gives values of the type `element`.
    pub(super) fn iterable_member(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        name: &[u8],
        (element, source): (Type, mir::Expression),
        arguments: &ArgumentList<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let (arguments, _) = self.in_parameter_order(expression, arguments)?;
        let argument = arguments.first().map(|argument| argument.value);

        match (name, argument) {
            (b"toList", None) => {
                let list = Type::List(element.element());
                if self.type_of(body, expression)? != list {
                    return self.refuse(expression, "A `List` of these values of an `Iterable`");
                }

                Ok(mir::Expression::Call(body.tables.listed(element, list), vec![source]))
            }
            (b"take", Some(count)) => {
                let count = match self.expression_as(body, count, Some(Type::Int))? {
                    mir::Expression::Int(count) if count >= 0 => mir::Expression::Int(count),
                    count => mir::Expression::Call(body.tables.counted(), vec![count]),
                };

                Ok(mir::Expression::Call(body.tables.first_of(element), vec![source, count]))
            }
            (b"filter" | b"map", Some(function)) => {
                let kind = self.type_of(body, function)?;
                let given = match function_of(kind) {
                    Some((taken, Some(given))) if *taken == [element] => given,
                    _ => return self.refuse(expression, "A function of this type over an `Iterable`"),
                };
                let yields = match self.value_of(body, expression) {
                    Some(Concrete::Iterable(element)) => element.kind(),
                    _ => return self.refuse(expression, "This method of an `Iterable`"),
                };
                let is_filter = name == b"filter";
                if (is_filter && given != Type::Bool) || (!is_filter && given != yields) {
                    return self.refuse(expression, "A function of this type over an `Iterable`");
                }
                let function = self.expression_as(body, function, Some(kind))?;
                let stage = body.tables.stage(is_filter, element, kind, given);

                Ok(mir::Expression::Call(stage, vec![source, function]))
            }
            _ => self.refuse(expression, "This method of an `Iterable`"),
        }
    }
}

impl Tables {
    /// The function that gives a `List` of each value of the paused body it takes.
    fn listed(&self, element: Type, list: Type) -> mir::FunctionId {
        let [source, each, all] = [0, 1, 2].map(mir::Local);
        let append = mir::Statement::Append(mir::Place::Local(all), mir::Expression::Current(each, element));
        let mut body = vec![mir::Statement::Set(all, mir::Expression::List(element.element(), Vec::new()))];
        body.append(&mut read_all(each, mir::Expression::Local(source), vec![append]));
        body.push(mir::Statement::Return(Some(mir::Expression::Local(all))));

        self.written("toList", 1, vec![Type::Async, Type::Async, list], list, body)
    }

    /// The function that gives the count it takes, and throws for one below 0.
    fn counted(&self) -> mir::FunctionId {
        let count = || Box::new(mir::Expression::Local(mir::Local(0)));
        let message = Box::new(mir::Expression::Text(COUNT.as_bytes().to_vec()));
        let body = vec![
            mir::Statement::If {
                condition: mir::Expression::Binary(
                    mir::Binary::Less,
                    Type::Int,
                    count(),
                    Box::new(mir::Expression::Int(0)),
                ),
                then: vec![mir::Statement::Throw(mir::Expression::Exception(mir::Exception::Argument, message))],
                otherwise: Vec::new(),
            },
            mir::Statement::Return(Some(*count())),
        ];

        self.written("take", 1, vec![Type::Int], Type::Int, body)
    }

    /// The paused body that gives the first values of the one it takes, as many as its count says. It reads no value
    /// past the last one it gives.
    fn first_of(&self, element: Type) -> mir::FunctionId {
        let [source, count, each, given, held] = [0, 1, 2, 3, 4].map(mir::Local);
        let read = |local| Box::new(mir::Expression::Local(local));
        let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, read(given), Box::new(mir::Expression::Int(1)));
        let is_left = || mir::Expression::Binary(mir::Binary::Less, Type::Int, read(given), read(count));
        let turn = vec![
            mir::Statement::Set(held, mir::Expression::Current(each, element)),
            mir::Statement::Yield(*read(held)),
            mir::Statement::Set(given, next),
            mir::Statement::If { condition: is_left(), then: Vec::new(), otherwise: vec![mir::Statement::Break(0)] },
        ];
        let body = vec![
            mir::Statement::Set(given, mir::Expression::Int(0)),
            mir::Statement::If {
                condition: is_left(),
                then: read_all(each, *read(source), turn),
                otherwise: Vec::new(),
            },
        ];

        self.paused("take", 2, vec![Type::Async, Type::Int, Type::Async, Type::Int, element], element, body)
    }

    /// The paused body that reads the one it takes, and gives the values that its function holds for, or else what the
    /// function gives for each.
    fn stage(&self, is_filter: bool, element: Type, kind: Type, given: Type) -> mir::FunctionId {
        let [source, function, each, held] = [0, 1, 2, 3].map(mir::Local);
        let read = mir::Expression::Local;
        let answer = mir::Expression::Invoke(0, Some(given), vec![read(function), read(held)]);
        let (name, yields, turn) = if is_filter {
            let then = vec![mir::Statement::Yield(read(held))];

            ("filter", element, mir::Statement::If { condition: answer, then, otherwise: Vec::new() })
        } else {
            ("map", given, mir::Statement::Yield(answer))
        };
        let turn = vec![mir::Statement::Set(held, mir::Expression::Current(each, element)), turn];
        let body = read_all(each, read(source), turn);

        self.paused(name, 2, vec![Type::Async, kind, Type::Async, element], yields, body)
    }

    /// Writes a paused body of the compiler's own, and gives its number.
    fn paused(
        &self,
        name: &str,
        parameters: usize,
        locals: Vec<Type>,
        gives: Type,
        body: Vec<mir::Statement>,
    ) -> mir::FunctionId {
        let number = self.number_function();
        let name = format!("{name}${}", number.0).into_bytes();
        let yields = Some(gives);
        let function = mir::Function { name, parameters, locals, returns: None, asynchronous: false, yields, body };
        self.write_function(number, function);

        number
    }
}
