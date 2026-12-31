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

/// The starts of the names, after `sharp_`, of the runtime's functions that look nothing up by a name the program gives.
const PLAIN: [&str; 118] = [
    "abs_",
    "acos",
    "addcslashes",
    "allocate",
    "any_equals",
    "any_identical",
    "any_list_equals",
    "any_to_text",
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
    "directory_entries",
    "environment",
    "exception_",
    "exp",
    "explode",
    "fgets",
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

fn is_plain(name: &str) -> bool {
    name.strip_prefix("sharp_").is_none_or(|name| PLAIN.iter().any(|start| name.starts_with(start)))
}

/// Has the program link none of PHP's classes and functions but those it calls, where it calls nothing that looks one
/// up, and gives whether it is so. Such a program does not read the calls it is in either, so nothing walks its stack.
pub(super) fn leave_out<'context>(context: &'context Context, module: &Module<'context>) -> Result<bool, Failure> {
    let asks = module.get_functions().any(|function| {
        let called = function.as_global_value().as_pointer_value().get_first_use().is_some();

        called && function.count_basic_blocks() == 0 && function.get_name().to_str().is_ok_and(|name| !is_plain(name))
    });
    if asks {
        return Ok(false);
    }
    let pointer = context.ptr_type(AddressSpace::default());
    let given = module.add_function("sharp_built_ins", pointer.fn_type(&[], false), Some(Linkage::External));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(given, "entry"));
    builder.build_return(Some(&pointer.const_null()))?;
    let [walked, kept] = ["uwtable", "disable-tail-calls"];
    for function in module.get_functions() {
        function.remove_enum_attribute(AttributeLoc::Function, Attribute::get_named_enum_kind_id(walked));
        function.remove_string_attribute(AttributeLoc::Function, kept);
    }

    Ok(true)
}
