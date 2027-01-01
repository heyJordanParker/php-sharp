//! PHP's functions that sharp/runtime answers from its table, which compiled code calls by the number of the row.

use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use super::writes_argument;
use crate::front::Unsupported;
use crate::mir;

/// Each row of the table: the function's name, the arguments it writes and reads first, `caller` where its answer
/// depends on the class that calls it, and where the runtime has a function that runs it with no table, `alone` and the
/// arguments that may be an object of a class with no name.
const ROWS: &str = include_str!("../../../../../runtime/rows.txt");

/// The starts of the names of the functions that take an encoding.
#[cfg(feature = "llvm")]
const ENCODED: [&str; 4] = ["html", "iconv", "mb_", "utf8_"];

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
    b"class_uses",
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

/// The place of the function's row, what it writes and reads first, and whether it reads its caller.
fn row(name: &[u8]) -> Option<(i64, (u32, u32), bool)> {
    (0..).zip(ROWS.lines()).find_map(|(place, line)| {
        let mut parts = line.split(' ');
        parts.next().filter(|found| found.as_bytes().eq_ignore_ascii_case(name))?;
        let written = parts.next()?.parse().ok()?;
        let read = parts.next()?.parse().ok()?;

        Some((place, (written, read), parts.next() == Some("caller")))
    })
}

/// The line of the row the number names, and whether the call asks for what the row wrote.
fn line(number: i64) -> Option<(&'static str, bool)> {
    Some((ROWS.lines().nth(usize::try_from(number / 2).ok()?)?, number.rem_euclid(2) == 1))
}

/// The runtime's function that runs the row of the number with no table, so the program links no other row.
#[cfg(feature = "llvm")]
pub(crate) fn row_alone(number: i64) -> Option<String> {
    let (line, writing) = line(number)?;
    let (name, said) = line.split_once(' ')?;
    let writing = if writing { "_writing" } else { "" };

    said.contains(" alone ").then(|| format!("sharp_row_{name}{writing}"))
}

/// Whether the call of a row, with these arguments after its number, finds a class or a function of the program by its
/// name. One with a function of its own does so only for an object it is given, of which it says or asks something.
pub(crate) fn row_finds(arguments: &[mir::Expression]) -> bool {
    let [mir::Expression::Int(number), arguments @ ..] = arguments else {
        return true;
    };
    let Some(taken) = line(*number).and_then(|(line, _)| line.rsplit_once(" alone ")?.1.parse::<u32>().ok()) else {
        return true;
    };

    (0..).zip(arguments).any(|(place, argument)| taken & (1 << place) == 0 && may_be_an_object(argument))
}

/// Whether the row the call names reads an encoding by a name.
#[cfg(feature = "llvm")]
pub(crate) fn row_names_encodings(arguments: &[mir::Expression]) -> bool {
    let Some(mir::Expression::Int(number)) = arguments.first() else {
        return true;
    };

    line(*number).is_none_or(|(line, _)| ENCODED.iter().any(|start| line.starts_with(start)))
}

/// Whether the value may be an object, or an array that holds one.
fn may_be_an_object(argument: &mir::Expression) -> bool {
    match argument {
        mir::Expression::Boxed(kind, _) => matches!(kind, mir::Type::Object | mir::Type::Array | mir::Type::Mixed),
        mir::Expression::Null(_) => false,
        mir::Expression::At(_, inner) => may_be_an_object(inner),
        _ => true,
    }
}

/// Whether PHP's own function of the name is one of the table's.
pub(super) fn is_library(name: &[u8]) -> bool {
    row(name).is_some()
}

/// The number of the row that answers a call of `name` with `arguments` arguments from what it is passed alone, where
/// its answer doesn't depend on the class that calls it, and a bit for each argument it writes. A row that writes one
/// gives a list of its answer and then each argument as it left it.
pub(crate) fn row_number(name: &[u8], arguments: usize) -> Option<(i64, u32)> {
    // A compiled class does not list its methods, and `get_class()` alone asks which class it stands in.
    let unanswered = name == b"get_class_methods" || (name == b"get_class" && arguments == 0);
    let (place, (written, _), _) = row(name).filter(|(.., reads_caller)| !reads_caller && !unanswered)?;
    let written = if arguments > written.trailing_zeros() as usize { written } else { 0 };

    // A row's number is twice its place, and one more for what it wrote.
    Some((place * 2 + i64::from(written != 0), written))
}

/// The functions that give an object's properties by their names.
const DUMPS: [&[u8]; 10] = [
    b"serialize",
    b"var_export",
    b"var_dump",
    b"print_r",
    b"json_encode",
    b"get_object_vars",
    b"get_class_vars",
    b"property_exists",
    b"iterator_to_array",
    b"array_walk",
];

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
        let (Some((_, parameters, required, left)), Some((place, (written, _), reads_caller))) = (found, row(name))
        else {
            return Ok(None);
        };
        if !named {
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
        let (symbol, mut passed) = self.row_start(place, reads_caller);
        for (position, value) in placed.into_iter().take(next).enumerate() {
            passed.push(match value {
                Some(value) => self.value_of(body, value, mir::Type::Mixed)?,
                None => match position.checked_sub(*required).and_then(|at| left.get(at).copied().flatten()) {
                    Some(held) => super::boxed(mir::Type::Int, mir::Expression::Int(held)),
                    None => mir::Expression::Null(mir::Type::Mixed),
                },
            });
        }
        let called = self.located(expression, mir::Expression::Runtime(symbol, mir::Type::Mixed, passed));

        Ok(Some((called, mir::Type::Mixed)))
    }

    /// What a call of the row at `place` calls, with what it passes before the arguments.
    fn row_start(&self, place: i64, reads_caller: bool) -> (&'static str, Vec<mir::Expression>) {
        let mut passed = vec![mir::Expression::Int(place * 2)];
        // Compiled code says which class calls, and which one `static` names there. A script's site says both.
        if !reads_caller || self.script {
            return ("sharp_library_row", passed);
        }
        for class in [self.class, self.class_named_by_static()] {
            let held = &self.classes[class];
            let full = if held.name.is_empty() { Vec::new() } else { held.full.to_vec() };
            passed.push(mir::Expression::Text(full));
        }

        ("sharp_library_row_from", passed)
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
            let called = self.shown_class(self.class_named_by_static());

            return Ok((mir::Expression::Text(called), mir::Type::Text));
        }
        // A compiled class does not list its methods, and `get_class()` alone asks which class it stands in.
        let unanswered = name == b"get_class_methods" || (name == b"get_class" && arguments.is_empty());
        let found = row(name).filter(|_| !unanswered && !writes_argument(name));
        let Some((place, (written, read), reads_caller)) = found else {
            // A package's code runs until it reaches a call of a function there is none of.
            if self.stubs && row(name).is_none() {
                let message = [b"Call to undefined function ".as_slice(), name, b"()"].concat();
                let line = self.line_of(expression);
                let error = self.error_made(b"Error", line, mir::Expression::Text(message))?;

                return Ok((mir::Expression::Throw(Box::new(error), mir::Type::Mixed), mir::Type::Mixed));
            }
            return self.refuse(expression, "A call of this function");
        };
        self.unserializes |= name == b"unserialize" && !self.script;
        self.dumps |= DUMPS.contains(&name) && !self.script;
        // It names a method as text, so every method a call by name reaches is written.
        self.computed |= name == b"is_callable" && !self.script;
        if FINDS.contains(&name) {
            self.runs_text = true;
        }
        // A row's number is twice its place, and one more for what it wrote.
        if written != 0 && arguments.len() > written.trailing_zeros() as usize {
            return self.writing_call(body, expression, name, arguments, (written, read), Some(place * 2 + 1));
        }
        let (symbol, mut passed) = self.row_start(place, reads_caller);
        for argument in arguments {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        let called = mir::Expression::Runtime(symbol, mir::Type::Mixed, passed);

        Ok((self.located(expression, called), mir::Type::Mixed))
    }

    /// The call, with the file and line compiled code gives what it throws with no place of its own, as an `Error`
    /// the runtime raises has none.
    pub(super) fn located(&self, node: &impl HasSpan, call: mir::Expression) -> mir::Expression {
        if self.script {
            return call;
        }
        let site = mir::Site { file: self.file.to_owned(), line: self.line_of(node) };

        mir::Expression::Called(site, Box::new(call))
    }
}

/// The functions a call may name the arguments of: their parameters, how many a call must give, and what each
/// other holds where the call leaves it out, none for one the function only writes.
type Named = (&'static [u8], &'static [&'static [u8]], usize, &'static [Option<i64>]);

const NAMED: &[Named] = &[
    (b"array_slice", &[b"array", b"offset", b"length", b"preserve_keys"], 2, &[None, Some(0)]),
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
