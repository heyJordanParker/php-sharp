//! What type an expression gives, which the code of the program does not write beside most of them.

use crate::mir::Binary;
use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Type;

/// The types of the places of a program.
pub(crate) struct Kinds {
    /// The type of each local of each function.
    pub(crate) locals: Vec<Vec<Type>>,
    /// What the body of each function returns, and whether a call of it gives that.
    gives: Vec<Option<Type>>,
    pub(crate) plain: Vec<bool>,
    /// The type of each field of each class.
    fields: Vec<Vec<Type>>,
}

const fn is_comparison(operator: Binary) -> bool {
    matches!(
        operator,
        Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
            | Binary::Equal
            | Binary::NotEqual
    )
}

impl Kinds {
    pub(crate) fn of(classes: &[Class], functions: &[Function]) -> Self {
        Self {
            locals: functions.iter().map(|function| function.locals.clone()).collect(),
            gives: functions.iter().map(|function| function.returns).collect(),
            plain: functions.iter().map(|function| !function.asynchronous && function.yields.is_none()).collect(),
            fields: classes.iter().map(|class| class.fields.clone()).collect(),
        }
    }

    /// The type of the expression of the function, where that is easy to say.
    pub(crate) fn kind(&self, at: usize, expression: &Expression) -> Option<Type> {
        Some(match expression {
            Expression::Local(local) | Expression::Assign(local, _) | Expression::Replace(local, _) => {
                self.locals[at][local.0]
            }
            Expression::At(_, value) | Expression::Then(_, value) | Expression::Around(_, value, _) => {
                self.kind(at, value)?
            }
            Expression::Whole(..) => Type::Int,
            Expression::Small(width, _) => Type::Small(*width),
            Expression::Conditional(_, one, other) => self.kind(at, one).or_else(|| self.kind(at, other))?,
            Expression::Call(called, _) if self.plain[called.0] => self.gives[called.0]?,
            Expression::Call(..) => Type::Async,
            Expression::Invoke(_, Some(kind), _)
            | Expression::Index(_, _, kind)
            | Expression::Find(_, _, kind)
            | Expression::Lookup(_, _, _, kind)
            | Expression::Take(_, _, _, kind)
            | Expression::EntryKey(_, _, kind, _)
            | Expression::EntryValue(_, _, kind, _)
            | Expression::Runtime(_, kind, _)
            | Expression::Given(_, kind, _)
            | Expression::Throw(_, kind)
            | Expression::Leave(_, kind)
            | Expression::Null(kind)
            | Expression::Unboxed(kind, _)
            | Expression::Mutate(_, _, _, Some(kind)) => *kind,
            Expression::Field(_, class, field) | Expression::SetField(_, class, field, _) => {
                self.fields[class.0][*field]
            }
            Expression::Part(value, field) => match self.kind(at, value)? {
                Type::Struct(flat) => flat.fields[*field],
                _ => return None,
            },
            Expression::Value(flat, ..) | Expression::Fields(flat, ..) => Type::Struct(*flat),
            Expression::SetElement(_, _, value) | Expression::Put(_, _, Some(value), _) => self.kind(at, value)?,
            Expression::Int(_)
            | Expression::Count(_)
            | Expression::Size(_)
            | Expression::Places(_)
            | Expression::TextLength(_)
            | Expression::FloatToInt(_) => Type::Int,
            Expression::Float(_) | Expression::IntToFloat(_) => Type::Float,
            Expression::Bool(_) | Expression::And(..) | Expression::Or(..) | Expression::IsNull(_) => Type::Bool,
            Expression::Binary(operator, kind, ..) if !is_comparison(*operator) => *kind,
            Expression::Binary(..) => Type::Bool,
            Expression::Text(_) | Expression::Join(_) | Expression::IntToText(_) => Type::Text,
            Expression::List(element, _) | Expression::ListJoin(element, ..) => Type::List(*element),
            Expression::Keys(..) | Expression::Values(..) | Expression::Sorted(..) => Type::List(Element::Counted),
            Expression::Ranked(..) => Type::List(Element::Word),
            Expression::New(..)
            | Expression::Allocate(_)
            | Expression::Initialize(..)
            | Expression::Case(..)
            | Expression::Statics(_)
            | Expression::Facts => Type::Object,
            Expression::Table { values, .. } => Type::Table { text: false, values: *values },
            _ => return None,
        })
    }
}
