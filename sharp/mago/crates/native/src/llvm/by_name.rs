//! Whether a program can ask for one of PHP's own classes or functions by name.
//!
//! The runtime's table of names holds all of them, so a program that links the table's whole start links every function
//! of the runtime. Most programs name what they call in their code, and link that alone.

use inkwell::AddressSpace;
use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValue;

use super::Failure;
use super::wasm;
use crate::mir::Expression;
use crate::mir::Json;
use crate::mir::Program;
use crate::walk::Node;
use crate::walk::each_in;

/// The starts of the names, after `sharp_`, of the runtime's functions that look nothing up by a name the program gives.
const PLAIN: [&str; 125] = [
    "abs_",
    "acos",
    "addcslashes",
    "allocate",
    "any_equals",
    "any_identical",
    "any_list_equals",
    "any_to_text",
    "array_new",
    "array_push",
    "array_set",
    "asin",
    "at_once_refusal",
    "atan",
    "base64_",
    "base_convert",
    "bccomp",
    "bin2hex",
    "box",
    "byte_values",
    "ceil",
    "characters",
    "chdir",
    "chr",
    "code_points",
    "command_line",
    "compare",
    "console_",
    "cos",
    "crc32",
    "current_directory",
    "cycle_",
    "database_",
    "deadlock",
    "directory_entries",
    "drop",
    "environment",
    "exception_",
    "exp",
    "explode",
    "fgets",
    "files_",
    "files_call",
    "filter_",
    "float_",
    "floor",
    "free",
    "getenv",
    "gethostname",
    "greater_",
    "handles",
    "hash_",
    "hex2bin",
    "html_",
    "implode",
    "inet_",
    "int_",
    "ints_",
    "intval",
    "is_environment",
    "is_finite",
    "is_infinite",
    "is_nan",
    "is_numeric",
    "json_",
    "keep_arguments",
    "key_threw",
    "lesser_",
    "levenshtein",
    "list_",
    "log",
    "ltrim",
    "map_equals",
    "max",
    "mb_",
    "min",
    "normalizer_normalize",
    "number_",
    "object_equals",
    "ord",
    "out_of_memory",
    "pack",
    "packed_",
    "parallel",
    "parse",
    "path_",
    "paused",
    "pending_",
    "pow",
    "preg_",
    "processor_count",
    "putenv",
    "raise",
    "rawurl",
    "request_",
    "resumed",
    "round",
    "row_",
    "rtrim",
    "secret_",
    "set_equals",
    "set_key",
    "shutdown",
    "signal_count",
    "silenced_warning",
    "sin",
    "sprintf_values",
    "sqrt",
    "statics_",
    "stored_value",
    "str",
    "substr",
    "table_",
    "tan",
    "text_",
    "thrown",
    "trace_table",
    "trim",
    "typed_",
    "ucfirst",
    "uncaught",
    "verify_hash",
    "wait",
    "weak_freed",
    "zone_",
];

/// Whether code names an encoding of text that is not UTF-8, or one it works out. A trim takes none.
fn names_encodings(program: &Program) -> bool {
    let mut names = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(
                Expression::Runtime(symbol, _, arguments) | Expression::Given(symbol, _, arguments),
            ) = node
            {
                let is_utf8 = matches!(arguments.last(), Some(Expression::Text(name)) if name == b"UTF-8");
                names |= symbol.starts_with("sharp_mb_")
                    && !symbol.ends_with("trim")
                    && (!is_utf8 || *symbol == "sharp_mb_convert_encoding");
            }
        });
    }

    names
}

/// Whether an object of the program holds a `Secret`.
fn holds_secrets(program: &Program) -> bool {
    program.classes.iter().any(|class| match &class.json {
        Some(Json::Secret(_)) => true,
        Some(Json::Object { fields, .. }) => fields.iter().any(|member| !member.sealed.is_empty()),
        _ => false,
    })
}

fn is_plain(name: &str) -> bool {
    name.strip_prefix("sharp_").is_none_or(|name| PLAIN.iter().any(|start| name.starts_with(start)))
}

/// Has the program link none of PHP's classes and functions but those it calls, where it calls nothing that looks one
/// up, and gives whether it is so. Such a program does not read the calls it is in either, so nothing walks its stack.
/// It links no other part of engine/parts.c that it can't reach. `names_classes` says that it declares its classes by
/// their names.
pub(super) fn leave_out<'context>(
    context: &'context Context,
    module: &Module<'context>,
    program: &Program,
    names_classes: bool,
) -> Result<bool, Failure> {
    let asks = module.get_functions().any(|function| {
        let called = function.as_global_value().as_pointer_value().get_first_use().is_some();

        called && function.count_basic_blocks() == 0 && function.get_name().to_str().is_ok_and(|name| !is_plain(name))
    });
    let hosted = wasm::is_target(module);
    if asks && !hosted {
        return Ok(false);
    }
    // A module holds the functions of PHP's that it names and no others, so it knows whether one takes an encoding.
    let encodes = names_encodings(program) || (asks && wasm::names_any(module, program, &["mb_", "iconv"]));
    let pointer = context.ptr_type(AddressSpace::default());
    let mut without = Vec::new();
    without.extend((!asks).then_some("sharp_built_ins"));
    without.extend((!asks && !names_classes).then_some("sharp_named_classes"));
    without.extend((!encodes).then_some("sharp_encodings"));
    without.extend((!holds_secrets(program)).then_some("sharp_secrets"));
    for part in without {
        let given = module.add_function(part, pointer.fn_type(&[], false), Some(Linkage::External));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(given, "entry"));
        builder.build_return(Some(&pointer.const_null()))?;
    }
    if asks {
        return Ok(false);
    }
    let [walked, kept] = ["uwtable", "disable-tail-calls"];
    for function in module.get_functions() {
        function.remove_enum_attribute(AttributeLoc::Function, Attribute::get_named_enum_kind_id(walked));
        function.remove_string_attribute(AttributeLoc::Function, kept);
    }

    Ok(true)
}
