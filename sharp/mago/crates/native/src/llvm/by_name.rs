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
use crate::mir::Expression;
use crate::mir::Json;
use crate::mir::Program;
use crate::php::library::row_names_encodings;
use crate::walk::Node;
use crate::walk::each_in;

/// The starts of the names, after `sharp_`, of the runtime's functions that look nothing up by a name the program gives.
const PLAIN: [&str; 153] = [
    "abs_",
    "acos",
    "acquire",
    "addcslashes",
    "allocate",
    "any_equals",
    "any_identical",
    "any_list_equals",
    "any_to_text",
    "app_",
    "array_",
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
    "chain",
    "characters",
    "chdir",
    "chr",
    "class_",
    "code_points",
    "command_line",
    "compare",
    "console_",
    "cos",
    "crc32",
    "current_directory",
    "cycle_",
    "cycles",
    "database_",
    "deadlock",
    "directory_entries",
    "document_",
    "emit",
    "environment",
    "exception_",
    "exp",
    "fgets",
    "files_call",
    "filter_",
    "float_",
    "floor",
    "frame_enter",
    "frame_leave",
    "free",
    "function_is",
    "getenv",
    "gethostname",
    "greater_",
    "handles",
    "hash_",
    "header",
    "hex2bin",
    "html_",
    "implode",
    "inet_",
    "int_",
    "ints_",
    "intval",
    "is_collection_class",
    "is_environment",
    "is_finite",
    "is_infinite",
    "is_nan",
    "is_numeric",
    "json_",
    "keep_arguments",
    "key_threw",
    "lazy_",
    "leading_",
    "lesser_",
    "levenshtein",
    "list_",
    "log",
    "ltrim",
    "map_equals",
    "max",
    "mb_",
    "min",
    "mixed_bool",
    "mixed_float",
    "mixed_int",
    "mixed_text",
    "no_heads",
    "normalizer_normalize",
    "not_object",
    "number_",
    "object_equals",
    "object_id",
    "ord",
    "out_of_memory",
    "pack",
    "parallel",
    "parse",
    "path_",
    "paused",
    "pending",
    "pow",
    "preg_",
    "processor_count",
    "program_is",
    "publish",
    "putenv",
    "raise",
    "rawurl",
    "request_",
    "resolve",
    "resumed",
    "round",
    "row_",
    "rtrim",
    "run_",
    "scope_",
    "secret_",
    "set_equals",
    "set_key",
    "shared_",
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
    "synchronized_",
    "table_",
    "tan",
    "test_",
    "text_",
    "thrown",
    "toml_",
    "trace_table",
    "trim",
    "typed_",
    "ucfirst",
    "uncaught",
    "unwritten",
    "url_places",
    "verify_hash",
    "wait",
    "weak_",
    "width",
    "yaml_",
    "zone_",
];

/// Whether code names an encoding of text that is not UTF-8, or one it works out. A trim takes none.
fn names_encodings(program: &Program) -> bool {
    let mut names = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Runtime("sharp_library_row", _, arguments)) = node {
                names |= row_names_encodings(arguments);
            } else if let Node::Expression(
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
    if asks {
        return Ok(false);
    }
    let pointer = context.ptr_type(AddressSpace::default());
    let mut without = vec!["sharp_built_ins"];
    without.extend((!names_classes).then_some("sharp_named_classes"));
    without.extend((!names_encodings(program)).then_some("sharp_encodings"));
    without.extend((!holds_secrets(program)).then_some("sharp_secrets"));
    for part in without {
        let given = module.add_function(part, pointer.fn_type(&[], false), Some(Linkage::External));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(given, "entry"));
        builder.build_return(Some(&pointer.const_null()))?;
    }
    let [walked, kept] = ["uwtable", "disable-tail-calls"];
    for function in module.get_functions() {
        function.remove_enum_attribute(AttributeLoc::Function, Attribute::get_named_enum_kind_id(walked));
        function.remove_string_attribute(AttributeLoc::Function, kept);
    }

    Ok(true)
}
