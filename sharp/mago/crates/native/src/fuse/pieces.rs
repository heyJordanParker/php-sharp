//! The members of a `string` that cut it into a `List`, as the loop that a walk over the pieces can run in.

use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

const TEXT: Expression = Expression::Local(Local(0));

/// Where the pieces of a text end.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum End {
    Delimiter(Vec<u8>),
    Line,
    Character,
}

/// Where the pieces end that the function cuts its first argument into, where it does nothing else.
pub(crate) fn cut(function: &Function, arguments: &[Expression]) -> Option<End> {
    let returned = |statement: &Statement| match statement {
        Statement::Return(Some(value)) => match bare(value) {
            Expression::Runtime(symbol, _, taken) => Some((*symbol, taken.clone())),
            _ => None,
        },
        _ => None,
    };
    match function.body.as_slice() {
        [Statement::Return(Some(value))] if function.parameters == 1 => match bare(value) {
            Expression::Runtime("sharp_characters", _, taken) if *taken == [TEXT] => Some(End::Character),
            // The pattern of a line's end is never wrong, so it always gives the lines.
            Expression::Conditional(none, whole, lines) => match (bare(none), bare(whole), bare(lines)) {
                (Expression::IsNull(assigned), Expression::List(_, held), Expression::Local(read))
                    if *held == [TEXT]
                        && matches!(bare(assigned), Expression::Assign(set, found) if set == read
                            && matches!(bare(found), Expression::Runtime("sharp_text_lines", _, taken)
                                if *taken == [TEXT])) =>
                {
                    Some(End::Line)
                }
                _ => None,
            },
            _ => None,
        },
        // With a delimiter and no limit, `split` gives what the runtime cuts.
        [Statement::If { condition: negative, .. }, Statement::If { condition: some, then, .. }, ..]
            if let [_, Expression::Text(delimiter), Expression::Int(0)] = arguments
                && let [cuts] = then.as_slice() =>
        {
            let [separator, limit] = [1, 2].map(|local| Box::new(Expression::Local(Local(local))));
            let is_negative = Expression::Binary(Binary::Less, Type::Int, limit, Box::new(Expression::Int(0)));
            let is_some =
                Expression::Binary(Binary::NotEqual, Type::Text, separator, Box::new(Expression::Text(Vec::new())));
            let (symbol, taken) = returned(cuts)?;
            let whole = symbol == "sharp_explode" && taken.first() == Some(&Expression::Local(Local(1)));

            (whole
                && taken.get(1) == Some(&TEXT)
                && matches!(taken.get(2).map(bare), Some(Expression::Conditional(_, most, _)) if **most == Expression::Int(i64::MAX))
                && *bare(negative) == is_negative
                && *bare(some) == is_some
                && !delimiter.is_empty())
            .then(|| End::Delimiter(delimiter.clone()))
        }
        _ => None,
    }
}

/// The function that cuts its first parameter as `end` says, with the parameters of the one it stands for.
pub(super) fn cuts(end: &End, function: &Function) -> Function {
    let first = function.parameters;
    let [text, start, stop, made] = [0, 1, 2, 3].map(|local| Local(first + local));
    let local = Expression::Local;
    let asked = |symbol, taken| Expression::Runtime(symbol, Type::Int, taken);
    let whole = match end {
        End::Character => Expression::Runtime("sharp_text_readable", Type::Text, vec![TEXT]),
        End::Delimiter(_) | End::Line => TEXT,
    };
    // A text without a character has no piece, where any other cut gives one empty piece.
    let begin = match end {
        End::Character => {
            let length = Box::new(Expression::TextLength(Box::new(local(text))));
            let empty = Expression::Binary(Binary::Equal, Type::Int, length, Box::new(Expression::Int(0)));

            Expression::Conditional(Box::new(empty), Box::new(Expression::Int(-1)), Box::new(Expression::Int(0)))
        }
        End::Delimiter(_) | End::Line => Expression::Int(0),
    };
    let (ends, next) = match end {
        End::Delimiter(delimiter) => (
            asked("sharp_text_until", vec![local(text), Expression::Text(delimiter.clone()), local(start)]),
            asked("sharp_text_after", vec![local(text), local(stop), Expression::Int(delimiter.len() as i64)]),
        ),
        End::Character => (
            asked("sharp_text_character_end", vec![local(text), local(start)]),
            asked("sharp_text_after", vec![local(text), local(stop), Expression::Int(0)]),
        ),
        End::Line => (
            asked("sharp_text_line_end", vec![local(text), local(start)]),
            asked("sharp_text_line_after", vec![local(text), local(stop)]),
        ),
    };
    let piece = Expression::Runtime("sharp_text_part", Type::Text, vec![local(text), local(start), local(stop)]);
    let zero = Box::new(Expression::Int(0));
    let turns = Statement::Loop {
        // No piece starts after the last one.
        condition: Expression::Binary(Binary::GreaterOrEqual, Type::Int, Box::new(local(start)), zero),
        body: vec![Statement::Set(stop, ends), Statement::Append(Place::Local(made), piece)],
        step: vec![Statement::Set(start, next)],
        test_first: true,
    };
    let list = Type::List(Element::Counted);

    Function {
        name: function.name.clone(),
        parameters: first,
        locals: [&function.locals[..first], &[Type::Text, Type::Int, Type::Int, list]].concat(),
        returns: Some(list),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(text, whole),
            Statement::Set(start, begin),
            Statement::Set(made, Expression::List(Element::Counted, Vec::new())),
            turns,
            Statement::Return(Some(local(made))),
        ],
    }
}

/// The function that gives the characters of a text in a list, the last one first.
pub(super) fn backward() -> Function {
    let [text, start, stop, made] = [1, 2, 3, 4].map(Local);
    let local = Expression::Local;
    let asked = |symbol, kind, taken| Expression::Runtime(symbol, kind, taken);
    let before = asked("sharp_text_character_before", Type::Int, vec![local(text), local(stop)]);
    let character = asked("sharp_text_part", Type::Text, vec![local(text), local(start), local(stop)]);
    let zero = Box::new(Expression::Int(0));
    let turns = Statement::Loop {
        condition: Expression::Binary(Binary::Greater, Type::Int, Box::new(local(stop)), zero),
        body: vec![Statement::Set(start, before), Statement::Append(Place::Local(made), character)],
        step: vec![Statement::Set(stop, local(start))],
        test_first: true,
    };
    let list = Type::List(Element::Counted);

    Function {
        name: b"backward".to_vec(),
        parameters: 1,
        locals: vec![Type::Text, Type::Text, Type::Int, Type::Int, list],
        returns: Some(list),
        asynchronous: false,
        yields: None,
        body: vec![
            Statement::Set(text, asked("sharp_text_readable", Type::Text, vec![TEXT])),
            Statement::Set(stop, Expression::TextLength(Box::new(local(text)))),
            Statement::Set(made, Expression::List(Element::Counted, Vec::new())),
            turns,
            Statement::Return(Some(local(made))),
        ],
    }
}

pub(super) fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}
