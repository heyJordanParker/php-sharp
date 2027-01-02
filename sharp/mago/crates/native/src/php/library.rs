//! PHP's functions that sharp/runtime answers from its table, which compiled code calls by the number of the row.

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Statement;
use mago_syntax::parser::parse_file_content;

use super::Body;
use super::Front;
use super::Value;
use super::writes_argument;
use crate::front::Unsupported;
use crate::mir;

/// Each row of the table: the function's name, the arguments it writes and reads first, `caller` where its answer
/// depends on the class that calls it, and `alone` where the runtime has a function that runs it with no table.
const ROWS: &str = include_str!("../../../../../runtime/rows.txt");

/// Each function of the table as PHP declares it, which a call that names its arguments reads.
const SIGNATURES: &[u8] = include_bytes!("../../../../../runtime/signatures.php");

/// The parameters of each function of [`SIGNATURES`], by its name.
pub(super) type Signatures<'program> = HashMap<&'program [u8], &'program FunctionLikeParameterList<'program>>;

/// Reads the parameters of each function of the library, as PHP declares them.
pub(super) fn signatures(arena: &LocalArena) -> Signatures<'_> {
    let program = parse_file_content(arena, FileId::new(b"signatures.php"), SIGNATURES);
    let functions = program.statements.iter().filter_map(|statement| match statement {
        Statement::Function(function) => Some((function.name.value, &function.parameter_list)),
        _ => None,
    });

    functions.collect()
}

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

/// The runtime's function that runs the row of the number with no table, so the program links no other row.
#[cfg(feature = "llvm")]
pub(crate) fn row_alone(number: i64) -> Option<String> {
    let line = ROWS.lines().nth(usize::try_from(number / 2).ok()?)?;
    let (name, said) = line.split_once(' ')?;

    said.ends_with(" alone").then(|| format!("sharp_row_{name}"))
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

impl<'program> Front<'program> {
    /// What a call of one of PHP's functions that names an argument gives each of its parameters, in their order, up
    /// to the last it gives: the default of each it leaves out. It says too whether the call wrote them in that order.
    fn named_arguments<'argument>(
        &self,
        node: &Expression<'_>,
        name: &[u8],
        arguments: &'argument [Argument<'argument>],
    ) -> Result<(Vec<&'argument Expression<'argument>>, bool), Unsupported>
    where
        'program: 'argument,
    {
        let Some(list) = self.signatures.get(name).copied() else {
            return self.refuse(node, "A named argument of this function");
        };
        let mut placed: Vec<Option<&'argument Expression<'argument>>> = Vec::with_capacity(arguments.len());
        let mut reached = 0;
        let mut ordered = true;
        for argument in arguments {
            let one = match argument {
                Argument::Positional(one) => {
                    placed.push(Some(one.value));
                    continue;
                }
                Argument::Named(one) => one,
            };
            let at = list.parameters.iter().position(|parameter| {
                parameter.ellipsis.is_none() && parameter.variable.name.strip_prefix(b"$") == Some(one.name.value)
            });
            let Some(at) = at else {
                return self.refuse(argument, "A named argument of no parameter");
            };
            if placed.len() <= at {
                placed.resize(at + 1, None);
            }
            if placed[at].replace(one.value).is_some() {
                return self.refuse(argument, "An argument given twice");
            }
            ordered &= at >= reached;
            reached = at;
        }
        let mut given = Vec::with_capacity(placed.len());
        for (at, value) in placed.into_iter().enumerate() {
            let default = || Some(list.parameters.iter().nth(at)?.default_value.as_ref()?.value);
            match value.or_else(default) {
                // PHP has no value for one of these that a call leaves out.
                Some(Expression::ConstantAccess(held)) if held.name.value() == b"UNKNOWN" => {
                    return self.refuse(node, "A call that leaves out an argument with no default");
                }
                Some(value) => given.push(value),
                None => return self.refuse(node, "A call with fewer arguments than parameters"),
            }
        }

        Ok((given, ordered))
    }

    /// A call of one of PHP's functions that names an argument. Those written out of their order are worked out in the
    /// order the call wrote them.
    pub(super) fn named_library_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[Argument<'_>],
    ) -> Result<Value, Unsupported> {
        let (given, ordered) = self.named_arguments(expression, name, arguments)?;
        if ordered {
            return self.function_called(body, expression, name, &given);
        }
        let mut ran = Vec::new();
        let mut held = Vec::new();
        for argument in arguments.iter().map(Argument::value) {
            if !matches!(argument, Expression::Literal(_) | Expression::Variable(_)) {
                held.push(self.hold(body, argument, &mut ran)?);
            }
        }
        let called = self.function_called(body, expression, name, &given);
        for place in held {
            body.held.remove(&place);
        }
        let (value, kind) = called?;

        Ok((mir::Expression::Around(ran, Box::new(value), Vec::new()), kind))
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
        // `get_class()` alone asks which class it stands in.
        let unanswered = name == b"get_class" && arguments.is_empty();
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
        // It lists the methods of any class a value names, which the description of the class tells.
        if name == b"get_class_methods" && !self.script {
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
        }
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
