//! PHP's functions that sharp/runtime answers from its table, which compiled code calls by the number of the row.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use super::writes_argument;
use crate::front::Unsupported;
use crate::mir;

/// Each row of the table: the function's name, and the arguments it writes and reads first.
const ROWS: &str = include_str!("../../../../../runtime/rows.txt");

/// The functions that find a class or a function by its name, which the program then declares.
const FINDS: &[&[u8]] = &[
    b"array_filter",
    b"array_map",
    b"array_walk",
    b"array_walk_recursive",
    b"call_user_func_array",
    b"class_exists",
    b"class_implements",
    b"class_parents",
    b"function_exists",
    b"interface_exists",
    b"method_exists",
    b"preg_replace_callback",
    b"preg_replace_callback_array",
    b"set_error_handler",
    b"spl_autoload_register",
    b"uasort",
    b"uksort",
    b"usort",
];

/// The functions whose answer depends on the class that calls them, which compiled code hands them none of.
const SCOPED: &[&[u8]] = &[b"get_called_class", b"get_class_methods", b"get_object_vars", b"is_callable"];

/// The place of the function's row, and what it writes and reads first.
fn row(name: &[u8]) -> Option<(i64, (u32, u32))> {
    (0..).zip(ROWS.lines()).find_map(|(place, line)| {
        let mut parts = line.split(' ');
        parts.next().filter(|found| found.as_bytes().eq_ignore_ascii_case(name))?;
        let written = parts.next()?.parse().ok()?;
        let read = parts.next()?.parse().ok()?;

        Some((place, (written, read)))
    })
}

impl Front<'_> {
    /// A call of one of PHP's functions that names an argument, or nothing for a call this does not place: one that
    /// names a parameter the function writes, or names the arguments out of the order of its parameters.
    pub(super) fn named_library_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[Argument<'_>],
    ) -> Result<Option<Value>, Unsupported> {
        let named = arguments.iter().any(|argument| matches!(argument, Argument::Named(_)));
        let found = NAMED.iter().find(|(function, ..)| *function == name);
        let (Some((_, parameters, required, left)), Some((place, (written, _)))) = (found, row(name)) else {
            return Ok(None);
        };
        if !named || self.script {
            return Ok(None);
        }
        let mut placed = vec![None; parameters.len()];
        let mut next = 0;
        for argument in arguments {
            let (position, value) = match argument {
                Argument::Positional(one) if one.ellipsis.is_none() => (next, one.value),
                Argument::Named(one) => {
                    let position = parameters.iter().position(|parameter| *parameter == one.name.value);
                    let Some(position) = position.filter(|position| *position >= next) else {
                        return Ok(None);
                    };

                    (position, one.value)
                }
                Argument::Positional(_) => return Ok(None),
            };
            let Some(slot) = placed.get_mut(position).filter(|_| written & (1 << position) == 0) else {
                return Ok(None);
            };
            *slot = Some(value);
            next = position + 1;
        }
        if placed.iter().take(*required).any(Option::is_none) {
            return Ok(None);
        }
        if FINDS.contains(&name) {
            self.runs_text = true;
        }
        let mut passed = vec![mir::Expression::Int(place * 2)];
        for (position, value) in placed.into_iter().take(next).enumerate() {
            passed.push(match value {
                Some(value) => self.value_of(body, value, mir::Type::Mixed)?,
                None => match position.checked_sub(*required).and_then(|at| left.get(at).copied().flatten()) {
                    Some(held) => super::boxed(mir::Type::Int, mir::Expression::Int(held)),
                    None => mir::Expression::Null(mir::Type::Mixed),
                },
            });
        }
        let called = self.at_line(expression, mir::Expression::Runtime("sharp_library_row", mir::Type::Mixed, passed));

        Ok(Some((called, mir::Type::Mixed)))
    }

    /// A call of a function of PHP's that compiled code has no function of its own for.
    pub(super) fn library_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        // The class `static` names, which a method that asks for it is written once for.
        if name == b"get_called_class" && arguments.is_empty() && !self.classes[self.class].name.is_empty() {
            let called = self.classes[self.class_named_by_static()].full.to_vec();

            return Ok((mir::Expression::Text(called), mir::Type::Text));
        }
        // Compiled code says which class it stands in, which decides the properties that are read.
        if name == b"get_object_vars" && arguments.len() == 1 && !self.script {
            let scope = if self.classes[self.class].name.is_empty() { &[] } else { self.classes[self.class].full };
            let object = self.value_of(body, arguments[0], mir::Type::Mixed)?;
            let passed = vec![object, mir::Expression::Text(scope.to_vec())];

            return Ok((mir::Expression::Runtime("sharp_object_vars", mir::Type::Mixed, passed), mir::Type::Mixed));
        }
        let scoped = SCOPED.contains(&name) || (name == b"get_class" && arguments.is_empty());
        let Some((place, (written, read))) = row(name).filter(|_| !scoped && !writes_argument(name)) else {
            return self.refuse(expression, "A call of this function");
        };
        self.unserializes |= name == b"unserialize" && !self.script;
        if FINDS.contains(&name) {
            self.runs_text = true;
        }
        // A row's number is twice its place, and one more for what it wrote.
        if written != 0 && arguments.len() > written.trailing_zeros() as usize {
            return self.writing_call(body, expression, name, arguments, (written, read), Some(place * 2 + 1));
        }
        let mut passed = vec![mir::Expression::Int(place * 2)];
        for argument in arguments {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        let called = mir::Expression::Runtime("sharp_library_row", mir::Type::Mixed, passed);

        Ok((self.at_line(expression, called), mir::Type::Mixed))
    }

    /// The call of a function of PHP's, after the program says which line it is made at.
    fn at_line(&self, expression: &Expression<'_>, call: mir::Expression) -> mir::Expression {
        let file = mir::Expression::Text(self.file.as_bytes().to_vec());
        let line = mir::Expression::Int(i64::from(self.line_of(expression)));
        let at = mir::Expression::Runtime("sharp_at", mir::Type::Mixed, vec![file, line]);

        mir::Expression::Around(vec![mir::Statement::Evaluate(at)], Box::new(call), Vec::new())
    }
}

/// The functions a call may name the arguments of: their parameters, how many a call must give, and what each
/// other holds where the call leaves it out, none for one the function only writes.
type Named = (&'static [u8], &'static [&'static [u8]], usize, &'static [Option<i64>]);

const NAMED: &[Named] = &[
    (b"preg_match", &[b"pattern", b"subject", b"matches", b"flags", b"offset"], 2, &[None, Some(0), Some(0)]),
    (b"preg_match_all", &[b"pattern", b"subject", b"matches", b"flags", b"offset"], 2, &[None, Some(0), Some(0)]),
    (b"preg_split", &[b"pattern", b"subject", b"limit", b"flags"], 2, &[Some(-1), Some(0)]),
    (b"preg_replace", &[b"pattern", b"replacement", b"subject", b"limit", b"count"], 3, &[Some(-1), None]),
    (
        b"preg_replace_callback",
        &[b"pattern", b"callback", b"subject", b"limit", b"count", b"flags"],
        3,
        &[Some(-1), None, Some(0)],
    ),
    (
        b"preg_replace_callback_array",
        &[b"pattern", b"subject", b"limit", b"count", b"flags"],
        2,
        &[Some(-1), None, Some(0)],
    ),
];
