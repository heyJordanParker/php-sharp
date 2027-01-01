//! The functions and constants of PHP, which `global.name` reaches, and the natives of `Internal.name`: a function is a
//! direct call of sharp/runtime's function, with the types the standard library declares, and a constant is its value.

use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Type;

/// A function of sharp/runtime.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Builtin {
    pub symbol: &'static str,
    pub parameters: &'static [Type],
    pub returns: Type,
    /// Whether it gives -1 where PHP gives `false`, which compiled code reads as null.
    pub missing: bool,
}

impl Builtin {
    /// What a call of it gives in compiled code.
    pub(crate) fn kind(self) -> Type {
        if self.missing { self.returns.maybe() } else { self.returns }
    }
}

/// Gives the number a `string` holds as its digits.
pub(crate) const WRITTEN: &str = "sharp_number_written";

/// PHP's `abs` of an `int`, which gives an `int`. `Int.abs` throws before it reaches the smallest one.
pub(crate) const INT_ABS: Builtin =
    Builtin { symbol: "sharp_abs_int", parameters: &[Type::Int], returns: Type::Int, missing: false };

/// PHP's `pack` of the values a `List<int>` holds.
pub(crate) const PACK_INTS: Builtin = Builtin {
    symbol: "sharp_pack_ints",
    parameters: &[Type::Text, Type::List(Element::Word)],
    returns: Type::Text,
    missing: false,
};

/// `max` and `min` of two `float`s, where the built-in of the name takes two `int`s.
pub(crate) fn of_floats(name: &[u8]) -> Option<Builtin> {
    let symbol = match name {
        b"max" => "sharp_greater_float",
        b"min" => "sharp_lesser_float",
        _ => return None,
    };

    Some(Builtin { symbol, parameters: &[Type::Float, Type::Float], returns: Type::Float, missing: false })
}

/// The function that runs `hash` of `values`, where the program names the algorithm of the one text it digests.
pub(crate) fn digest(values: &[Expression]) -> Option<&'static str> {
    let [_, Expression::Boxed(Type::Text, algorithm), Expression::Boxed(Type::Text, _)] = values else {
        return None;
    };
    match &**algorithm {
        Expression::Text(name) if name == b"sha256" => Some("sharp_hash_sha256"),
        Expression::Text(name) if name == b"sha512" => Some("sharp_hash_sha512"),
        _ => None,
    }
}

/// The function `name`, for a call with `arguments` arguments.
pub(crate) fn function(name: &[u8], arguments: usize) -> Option<Builtin> {
    if let Some(builtin) = text(name, arguments) {
        return Some(builtin);
    }
    const FLOAT: &[Type] = &[Type::Float];
    const TEXT: &[Type] = &[Type::Text];
    const TEXTS: &[Type] = &[Type::Text, Type::Text];
    const INTS: &[Type] = &[Type::List(Element::Word)];
    let (symbol, parameters, returns): (_, &[Type], _) = match name {
        b"abs" => ("sharp_abs_float", FLOAT, Type::Float),
        b"acos" => ("sharp_acos", FLOAT, Type::Float),
        b"asin" => ("sharp_asin", FLOAT, Type::Float),
        b"atan" => ("sharp_atan", FLOAT, Type::Float),
        b"atan2" => ("sharp_atan2", &[Type::Float, Type::Float], Type::Float),
        b"ceil" => ("sharp_ceil", FLOAT, Type::Float),
        b"cos" => ("sharp_cos", FLOAT, Type::Float),
        b"exp" => ("sharp_exp", FLOAT, Type::Float),
        b"floor" => ("sharp_floor", FLOAT, Type::Float),
        b"is_finite" => ("sharp_is_finite", FLOAT, Type::Bool),
        b"is_nan" => ("sharp_is_nan", FLOAT, Type::Bool),
        b"log" => ("sharp_log", FLOAT, Type::Float),
        b"log10" => ("sharp_log10", FLOAT, Type::Float),
        b"round" => ("sharp_round", &[Type::Float, Type::Int], Type::Float),
        b"sin" => ("sharp_sin", FLOAT, Type::Float),
        b"spl_object_id" => ("sharp_object_id", &[Type::Object], Type::Int),
        b"sqrt" => ("sharp_sqrt", FLOAT, Type::Float),
        b"tan" => ("sharp_tan", FLOAT, Type::Float),
        b"base64_encode" => ("sharp_base64_encode", TEXT, Type::Text),
        b"bin2hex" => ("sharp_bin2hex", TEXT, Type::Text),
        b"crc32" => ("sharp_crc32", TEXT, Type::Int),
        b"levenshtein" if arguments == 2 => ("sharp_levenshtein", TEXTS, Type::Int),
        b"intval" if arguments == 1 => ("sharp_intval", TEXT, Type::Int),
        // Only the standard library names them, with lists that hold a value.
        b"max" if arguments == 1 => ("sharp_max", INTS, Type::Int),
        b"max" if arguments == 2 => ("sharp_greater_int", &[Type::Int, Type::Int], Type::Int),
        b"min" if arguments == 2 => ("sharp_lesser_int", &[Type::Int, Type::Int], Type::Int),
        b"min" if arguments == 1 => ("sharp_min", INTS, Type::Int),
        b"hash_equals" => ("sharp_hash_equals", TEXTS, Type::Bool),
        b"is_numeric" => ("sharp_is_numeric", TEXT, Type::Bool),
        // `Decimal` and `BigInteger` check that both texts are numbers first, and give a scale of 0 or more.
        b"bccomp" if arguments == 3 => ("sharp_bccomp", &[Type::Text, Type::Text, Type::Int], Type::Int),
        // Both of `BigInteger`'s bases are from 2 to 36, and its number is one of its base.
        b"base_convert" => ("sharp_base_convert", &[Type::Text, Type::Int, Type::Int], Type::Text),
        b"ord" => ("sharp_ord", TEXT, Type::Int),
        b"rawurldecode" => ("sharp_rawurldecode", TEXT, Type::Text),
        b"rawurlencode" => ("sharp_rawurlencode", TEXT, Type::Text),
        b"str_contains" => ("sharp_str_contains", TEXTS, Type::Bool),
        b"str_ends_with" => ("sharp_str_ends_with", TEXTS, Type::Bool),
        b"str_starts_with" => ("sharp_str_starts_with", TEXTS, Type::Bool),
        b"strlen" => ("sharp_strlen", TEXT, Type::Int),
        b"strtolower" => ("sharp_strtolower", TEXT, Type::Text),
        b"strtoupper" => ("sharp_strtoupper", TEXT, Type::Text),
        b"ucfirst" => ("sharp_ucfirst", TEXT, Type::Text),
        _ => return None,
    };

    Some(Builtin { symbol, parameters, returns, missing: false })
}

/// `preg_match`'s `$matches`, a `Map<int|string, string>`, and `preg_match_all`'s, a `List` of them.
/// The `Map<string, string>` of a `parse`'s problems.
const PROBLEMS: Type = Type::Table { text: true, values: Element::Counted };
pub(crate) const GROUPS: Type = Type::Table { text: false, values: Element::Counted };
pub(crate) const SETS: Type = Type::List(Element::Counted);

/// The functions `string`'s members and `SystemEnvironment` run.
fn text(name: &[u8], arguments: usize) -> Option<Builtin> {
    const TEXT: Type = Type::Text;
    const INT: Type = Type::Int;
    const TEXTS: Type = Type::List(Element::Counted);
    let (symbol, parameters, returns, missing): (_, &[Type], _, _) = match name {
        b"mb_strlen" => ("sharp_mb_strlen", &[TEXT, TEXT], INT, false),
        b"mb_substr" => ("sharp_mb_substr", &[TEXT, INT, INT, TEXT], TEXT, false),
        b"mb_strpos" => ("sharp_mb_strpos", &[TEXT, TEXT, INT, TEXT], INT, true),
        b"mb_strrpos" => ("sharp_mb_strrpos", &[TEXT, TEXT, INT, TEXT], INT, true),
        b"mb_convert_case" => ("sharp_mb_convert_case", &[TEXT, INT, TEXT], TEXT, false),
        b"mb_trim" => ("sharp_mb_trim", &[TEXT, TEXT], TEXT, false),
        b"mb_ltrim" => ("sharp_mb_ltrim", &[TEXT, TEXT], TEXT, false),
        b"mb_rtrim" => ("sharp_mb_rtrim", &[TEXT, TEXT], TEXT, false),
        b"mb_strtolower" => ("sharp_mb_strtolower", &[TEXT, TEXT], TEXT, false),
        b"mb_strtoupper" => ("sharp_mb_strtoupper", &[TEXT, TEXT], TEXT, false),
        b"mb_ucfirst" => ("sharp_mb_ucfirst", &[TEXT, TEXT], TEXT, false),
        b"mb_lcfirst" => ("sharp_mb_lcfirst", &[TEXT, TEXT], TEXT, false),
        b"mb_str_pad" => ("sharp_mb_str_pad", &[TEXT, INT, TEXT, INT, TEXT], TEXT, false),
        b"mb_str_split" => ("sharp_mb_str_split", &[TEXT, INT, TEXT], TEXTS, false),
        b"mb_ord" => ("sharp_mb_ord", &[TEXT, TEXT], INT, true),
        b"mb_chr" => ("sharp_mb_chr", &[INT, TEXT], TEXT, false),
        b"substr" if arguments == 2 => ("sharp_substr_from", &[TEXT, INT], TEXT, false),
        b"substr" => ("sharp_substr", &[TEXT, INT, INT], TEXT, false),
        // Padded on the right, PHP's default side.
        b"str_pad" if arguments == 3 => ("sharp_str_pad", &[TEXT, INT, TEXT], TEXT, false),
        b"str_repeat" => ("sharp_str_repeat", &[TEXT, INT], TEXT, false),
        b"implode" => ("sharp_implode", &[TEXT, TEXTS], TEXT, false),
        b"explode" if arguments == 2 => ("sharp_explode_all", &[TEXT, TEXT], TEXTS, false),
        b"explode" => ("sharp_explode", &[TEXT, TEXT, INT], TEXTS, false),
        b"str_replace" => ("sharp_str_replace", &[TEXT, TEXT, TEXT], TEXT, false),
        b"strpos" if arguments == 3 => ("sharp_strpos_at", &[TEXT, TEXT, INT], INT, true),
        b"strcspn" if arguments == 3 => ("sharp_strcspn", &[TEXT, TEXT, INT], INT, false),
        b"strspn" if arguments == 2 => ("sharp_strspn_first", &[TEXT, TEXT], INT, false),
        b"strspn" if arguments == 3 => ("sharp_strspn", &[TEXT, TEXT, INT], INT, false),
        b"fgets" if arguments == 1 => ("sharp_fgets", &[Type::Mixed], TEXT, false),
        b"strpbrk" => ("sharp_strpbrk", &[TEXT, TEXT], TEXT, false),
        b"preg_match" if arguments == 2 => ("sharp_preg_match", &[TEXT, TEXT], INT, true),
        // The third argument takes the groups, which the call writes after it.
        b"preg_match" if arguments == 3 => ("sharp_preg_match_groups", &[TEXT, TEXT, GROUPS], INT, true),
        // As above, and the last argument says how the groups are ordered.
        b"preg_match_all" if arguments == 4 => ("sharp_preg_match_sets", &[TEXT, TEXT, SETS, INT], INT, true),
        // The last argument takes how many matches were replaced, which the call writes after it.
        b"preg_replace" if arguments == 5 => ("sharp_preg_replace_counted", &[TEXT, TEXT, TEXT, INT, INT], TEXT, false),
        b"preg_replace" if arguments == 3 => ("sharp_preg_replace_texts", &[TEXT, TEXT, TEXT], TEXT, false),
        b"preg_grep" if arguments == 2 => ("sharp_preg_grep_texts", &[TEXT, TEXTS], TEXTS, false),
        b"preg_quote" if arguments == 2 => ("sharp_preg_quote_texts", &[TEXT, TEXT], TEXT, false),
        b"preg_last_error_msg" if arguments == 0 => ("sharp_preg_last_error_msg_texts", &[], TEXT, false),
        b"preg_split" if arguments == 2 => ("sharp_preg_split", &[TEXT, TEXT], TEXTS, false),
        b"json_encode" if arguments == 1 => ("sharp_json_encode_value", &[Type::Mixed], TEXT, false),
        b"json_encode" if arguments == 2 => ("sharp_json_encode_flags", &[Type::Mixed, INT], TEXT, false),
        b"trim" if arguments == 1 => ("sharp_trim_text", &[TEXT], TEXT, false),
        b"trim" if arguments == 2 => ("sharp_trim_characters", &[TEXT, TEXT], TEXT, false),
        b"strpos" if arguments == 2 => ("sharp_strpos_first", &[TEXT, TEXT], INT, true),
        b"ltrim" if arguments == 2 => ("sharp_ltrim_characters", &[TEXT, TEXT], TEXT, false),
        b"str_split" if arguments == 1 => ("sharp_str_split", &[TEXT], TEXTS, false),
        b"intval" if arguments == 2 => ("sharp_intval_base", &[TEXT, INT], INT, false),
        b"hex2bin" => ("sharp_hex2bin", &[TEXT], TEXT, false),
        b"normalizer_normalize" => ("sharp_normalizer_normalize", &[TEXT, INT], TEXT, false),
        b"rtrim" if arguments == 2 => ("sharp_rtrim", &[TEXT, TEXT], TEXT, false),
        b"addcslashes" => ("sharp_addcslashes", &[TEXT, TEXT], TEXT, false),
        b"strtr" if arguments == 3 => ("sharp_strtr", &[TEXT, TEXT, TEXT], TEXT, false),
        b"base64_decode" if arguments == 2 => ("sharp_base64_decode", &[TEXT, Type::Bool], TEXT, false),
        b"parse_url" if arguments == 1 => ("sharp_parse_url", &[TEXT], Type::Mixed, false),
        b"filter_var" if arguments == 2 => ("sharp_filter_var", &[TEXT, INT], TEXT, false),
        // Its values follow the format, however many there are.
        b"filter_var" if arguments == 3 => ("sharp_filter_value", &[Type::Mixed, INT, INT], Type::Mixed, false),
        b"basename" if arguments == 1 => ("sharp_path_name", &[TEXT], TEXT, false),
        b"dirname" if arguments == 1 => ("sharp_path_directory", &[TEXT], TEXT, false),
        b"pathinfo" if arguments == 2 => ("sharp_path_part", &[TEXT, INT], TEXT, false),
        b"htmlspecialchars" if arguments == 1 => ("sharp_html_escape", &[TEXT], TEXT, false),
        b"htmlspecialchars_decode" if arguments == 1 => ("sharp_html_unescape", &[TEXT], TEXT, false),
        b"html_entity_decode" if arguments == 1 => ("sharp_html_decode_entities", &[TEXT], TEXT, false),
        b"strip_tags" if arguments == 1 => ("sharp_html_strip_tags", &[TEXT], TEXT, false),
        b"json_decode" if arguments == 2 => ("sharp_json_decode_as", &[TEXT, Type::Bool], Type::Mixed, false),
        b"sprintf" => ("sharp_sprintf_values", &[TEXT, Type::List(Element::Mixed)], TEXT, false),
        b"pack" => ("sharp_pack", &[TEXT, Type::List(Element::Mixed)], TEXT, false),
        // Only the format `C*` compiles, which gives a `List` where PHP gives an array.
        b"unpack" if arguments == 2 => ("sharp_byte_values", &[TEXT, TEXT], Type::List(Element::Word), false),
        b"inet_pton" => ("sharp_inet_pton", &[TEXT], TEXT, false),
        b"inet_ntop" => ("sharp_inet_ntop", &[TEXT], TEXT, false),
        b"chr" => ("sharp_chr", &[INT], TEXT, false),
        b"mb_convert_encoding" if arguments == 3 => ("sharp_mb_convert_encoding", &[TEXT, TEXT, TEXT], TEXT, false),
        b"getenv" if arguments == 0 => {
            ("sharp_environment", &[], Type::Table { text: true, values: Element::Counted }, false)
        }
        b"getenv" => ("sharp_getenv", &[TEXT], TEXT, false),
        b"putenv" => ("sharp_putenv", &[TEXT], Type::Bool, false),
        b"getcwd" => ("sharp_current_directory", &[], TEXT, false),
        b"chdir" => ("sharp_chdir", &[TEXT], Type::Bool, false),
        b"gethostname" => ("sharp_gethostname", &[], TEXT, false),
        b"str_getcsv" => ("sharp_str_getcsv", &[TEXT, TEXT, TEXT, TEXT], TEXTS, false),
        _ => return None,
    };

    Some(Builtin { symbol, parameters, returns, missing })
}

pub(crate) const INCLUDE_GLOBAL: &str = "sharp_include_global";
pub(crate) const WRITE_ELEMENT: &str = "sharp_write_global_element";

/// The function of `Internal.name`.
pub(crate) fn internal(name: &[u8], arguments: usize) -> Option<Builtin> {
    let global: Option<(&str, &[Type], Type)> = match (name, arguments) {
        (b"readGlobal", 1) => Some(("sharp_read_global", &[Type::Text], Type::Mixed)),
        (b"readGlobal", 2) => Some(("sharp_read_global_element", &[Type::Text, Type::Text], Type::Mixed)),
        (b"writeGlobal", 2) => Some(("sharp_write_global", &[Type::Text, Type::Mixed], Type::Text)),
        (b"writeGlobal", 3) => Some((WRITE_ELEMENT, &[Type::Text, Type::Mixed, Type::Text], Type::Text)),
        _ => None,
    };
    if let Some((symbol, parameters, returns)) = global {
        return Some(Builtin { symbol, parameters, returns, missing: false });
    }
    match name {
        b"includeGlobal" => {
            Some(Builtin { symbol: INCLUDE_GLOBAL, parameters: &[Type::Text], returns: Type::Text, missing: false })
        }
        b"directoryEntries" => Some(Builtin {
            symbol: "sharp_directory_entries",
            parameters: &[Type::Text],
            returns: Type::Table { text: true, values: Element::Byte },
            missing: false,
        }),
        b"silencedWarning" => {
            Some(Builtin { symbol: "sharp_silenced_warning", parameters: &[], returns: Type::Text, missing: false })
        }
        b"resolve" => Some(Builtin {
            symbol: "sharp_resolve",
            parameters: &[Type::Text],
            returns: Type::List(Element::Counted),
            missing: false,
        }),
        b"processorCount" => {
            Some(Builtin { symbol: "sharp_processor_count", parameters: &[], returns: Type::Int, missing: false })
        }
        b"text" => Some(Builtin {
            symbol: "sharp_text_of_bytes",
            parameters: &[Type::Text],
            returns: Type::Text,
            missing: false,
        }),
        b"jsonProblem" => Some(Builtin {
            symbol: "sharp_json_problem",
            parameters: &[Type::Mixed],
            returns: Type::List(Element::Counted),
            missing: false,
        }),
        b"jsonText" => {
            Some(Builtin { symbol: "sharp_json_text", parameters: &[Type::Mixed], returns: Type::Text, missing: false })
        }
        b"storedValue" => Some(Builtin {
            symbol: "sharp_stored_value",
            parameters: &[Type::Mixed],
            returns: Type::Mixed,
            missing: false,
        }),
        b"jsonDecode" => Some(Builtin {
            symbol: "sharp_json_decode",
            parameters: &[Type::Text],
            returns: Type::Mixed,
            missing: false,
        }),
        b"yamlDecode" => Some(Builtin {
            symbol: "sharp_yaml_decode",
            parameters: &[Type::Text],
            returns: Type::Mixed,
            missing: false,
        }),
        b"yamlEncode" => Some(Builtin {
            symbol: "sharp_yaml_encode",
            parameters: &[Type::Mixed],
            returns: Type::Text,
            missing: false,
        }),
        b"yamlPlaced" => Some(Builtin {
            symbol: "sharp_yaml_placed",
            parameters: &[Type::Text, PROBLEMS],
            returns: PROBLEMS,
            missing: false,
        }),
        b"tomlDecode" => Some(Builtin {
            symbol: "sharp_toml_decode",
            parameters: &[Type::Text],
            returns: Type::Mixed,
            missing: false,
        }),
        b"tomlEncode" => Some(Builtin {
            symbol: "sharp_toml_encode",
            parameters: &[Type::Mixed],
            returns: Type::Text,
            missing: false,
        }),
        b"tomlPlaced" => Some(Builtin {
            symbol: "sharp_toml_placed",
            parameters: &[Type::Text, PROBLEMS],
            returns: PROBLEMS,
            missing: false,
        }),
        b"imageDecode" => Some(Builtin {
            symbol: "sharp_image_decode",
            parameters: &[Type::Text, Type::Int],
            returns: Type::List(Element::Counted),
            missing: false,
        }),
        b"imageFromBlurhash" => Some(Builtin {
            symbol: "sharp_image_from_blurhash",
            parameters: &[Type::Text, Type::Int, Type::Int],
            returns: Type::List(Element::Counted),
            missing: false,
        }),
        b"imageWidth" => {
            Some(Builtin { symbol: "sharp_image_width", parameters: &[Type::Text], returns: Type::Int, missing: false })
        }
        b"imageHeight" => Some(Builtin {
            symbol: "sharp_image_height",
            parameters: &[Type::Text],
            returns: Type::Int,
            missing: false,
        }),
        b"imageResize" => Some(Builtin {
            symbol: "sharp_image_resize",
            parameters: &[Type::Text, Type::Int, Type::Int, Type::Text],
            returns: Type::Text,
            missing: false,
        }),
        b"imageCrop" => Some(Builtin {
            symbol: "sharp_image_crop",
            parameters: &[Type::Text, Type::Int, Type::Int, Type::Int, Type::Int],
            returns: Type::Text,
            missing: false,
        }),
        b"imageRotate" => Some(Builtin {
            symbol: "sharp_image_rotate",
            parameters: &[Type::Text, Type::Int],
            returns: Type::Text,
            missing: false,
        }),
        b"imageEncode" => Some(Builtin {
            symbol: "sharp_image_encode",
            parameters: &[Type::Text, Type::Text, Type::Text, Type::Text, Type::Int],
            returns: Type::List(Element::Counted),
            missing: false,
        }),
        b"imageBlurhash" => Some(Builtin {
            symbol: "sharp_image_blurhash",
            parameters: &[Type::Text, Type::Int, Type::Int],
            returns: Type::Text,
            missing: false,
        }),
        b"compare" => Some(Builtin {
            symbol: "sharp_compare",
            parameters: &[Type::Mixed, Type::Mixed],
            returns: Type::Int,
            missing: false,
        }),
        b"jsonEncode" => Some(Builtin {
            symbol: "sharp_json_encode",
            parameters: &[Type::Mixed, Type::Int, Type::Int],
            returns: Type::Text,
            missing: false,
        }),
        // The value a `Hashed` hashes and checks is given as its text, which the call writes first.
        b"hashValue" => Some(Builtin {
            symbol: "sharp_hash_value",
            parameters: &[Type::Mixed],
            returns: Type::Text,
            missing: false,
        }),
        b"verifyHash" => Some(Builtin {
            symbol: "sharp_verify_hash",
            parameters: &[Type::Text, Type::Mixed],
            returns: Type::Bool,
            missing: false,
        }),
        b"header" => Some(Builtin {
            symbol: "sharp_header",
            parameters: &[Type::Mixed, Type::Text],
            returns: Type::Text,
            missing: false,
        }),
        _ => None,
    }
}

pub(crate) fn constant(name: &[u8]) -> Option<Expression> {
    Some(match name {
        b"M_PI" => Expression::Float(std::f64::consts::PI),
        b"M_E" => Expression::Float(std::f64::consts::E),
        b"PHP_INT_MAX" => Expression::Int(i64::MAX),
        b"PHP_INT_MIN" => Expression::Int(i64::MIN),
        b"MB_CASE_TITLE" => Expression::Int(2),
        b"MB_CASE_FOLD_SIMPLE" => Expression::Int(7),
        b"STR_PAD_LEFT" => Expression::Int(0),
        b"FILTER_VALIDATE_BOOLEAN" => Expression::Int(258),
        b"FILTER_NULL_ON_FAILURE" => Expression::Int(0x0800_0000),
        b"PATHINFO_EXTENSION" => Expression::Int(4),
        b"PATHINFO_FILENAME" => Expression::Int(8),
        b"FILTER_VALIDATE_URL" => Expression::Int(273),
        b"FILTER_VALIDATE_EMAIL" => Expression::Int(274),
        b"FILTER_VALIDATE_IP" => Expression::Int(275),
        b"FILTER_VALIDATE_DOMAIN" => Expression::Int(277),
        b"FILTER_FLAG_HOSTNAME" => Expression::Int(0x0010_0000),
        b"PREG_SET_ORDER" => Expression::Int(2),
        b"SORT_REGULAR" => Expression::Int(0),
        b"SIGHUP" => Expression::Int(1),
        b"SIGINT" => Expression::Int(2),
        b"SIGQUIT" => Expression::Int(3),
        b"SIGTERM" => Expression::Int(15),
        b"STR_PAD_RIGHT" => Expression::Int(1),
        b"JSON_HEX_TAG" => Expression::Int(1),
        b"JSON_HEX_AMP" => Expression::Int(2),
        b"JSON_HEX_APOS" => Expression::Int(4),
        b"JSON_HEX_QUOT" => Expression::Int(8),
        b"JSON_UNESCAPED_SLASHES" => Expression::Int(64),
        b"JSON_UNESCAPED_UNICODE" => Expression::Int(256),
        b"JSON_UNESCAPED_LINE_TERMINATORS" => Expression::Int(2048),
        b"JSON_PRESERVE_ZERO_FRACTION" => Expression::Int(1024),
        _ => return None,
    })
}
