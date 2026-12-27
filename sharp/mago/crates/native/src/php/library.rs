//! PHP's functions that sharp/runtime answers from its table, which compiled code calls by the number of the row.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use super::writes_argument;
use crate::front::Unsupported;
use crate::mir;

/// Each row of the table: the function's name, the arguments it writes and reads first, and `caller` where its answer
/// depends on the class that calls it.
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
    b"is_callable",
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

impl Front<'_> {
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
        // A compiled class does not list its methods, and `get_class()` alone asks which class it stands in.
        let unanswered = name == b"get_class_methods" || (name == b"get_class" && arguments.is_empty());
        let found = row(name).filter(|_| !unanswered && !writes_argument(name));
        let Some((place, (written, read), reads_caller)) = found else {
            return self.refuse(expression, "A call of this function");
        };
        self.unserializes |= name == b"unserialize" && !self.script;
        // It names a method as text, so every method a call by name reaches is written.
        self.computed |= name == b"is_callable" && !self.script;
        if FINDS.contains(&name) {
            self.runs_text = true;
        }
        // It makes a `CURLFile` by its name, which the program then holds.
        if name == b"curl_file_create" {
            self.raises = true;
        }
        // A row's number is twice its place, and one more for what it wrote.
        if written != 0 && arguments.len() > written.trailing_zeros() as usize {
            return self.writing_call(body, expression, name, arguments, (written, read), Some(place * 2 + 1));
        }
        let mut passed = vec![mir::Expression::Int(place * 2)];
        // Compiled code says which class calls, and which one `static` names there. A script's site says both.
        let symbol = if reads_caller && !self.script {
            for class in [self.class, self.class_named_by_static()] {
                let held = &self.classes[class];
                let full = if held.name.is_empty() { Vec::new() } else { held.full.to_vec() };
                passed.push(mir::Expression::Text(full));
            }

            "sharp_library_row_from"
        } else {
            "sharp_library_row"
        };
        for argument in arguments {
            passed.push(self.value_of(body, argument, mir::Type::Mixed)?);
        }

        Ok((mir::Expression::Runtime(symbol, mir::Type::Mixed, passed), mir::Type::Mixed))
    }
}
