//! Compiles the PCRE2 that PHP's engine compiles, ext/pcre/pcre2lib, with PHP's settings, so a regular expression
//! answers natively as it does on the engine. A system's PCRE2 can be another release, so none is linked.

/// The files ext/pcre/config0.m4 names.
const SOURCES: [&str; 28] = [
    "auto_possess",
    "chartables",
    "chkdint",
    "compile",
    "config",
    "context",
    "convert",
    "dfa_match",
    "error",
    "extuni",
    "find_bracket",
    "jit_compile",
    "maketables",
    "match_data",
    "match",
    "newline",
    "ord2utf",
    "pattern_info",
    "script_run",
    "serialize",
    "string_utils",
    "study",
    "substitute",
    "substring",
    "tables",
    "ucd",
    "valid_utf",
    "xclass",
];

/// What ext/pcre/pcre2lib/config.h defines, which includes the engine's headers, so the build states it here.
const SETTINGS: [(&str, &str); 15] = [
    ("PCRE2_CODE_UNIT_WIDTH", "8"),
    ("SUPPORT_PCRE2_8", "1"),
    ("SUPPORT_UNICODE", "1"),
    ("SUPPORT_JIT", "1"),
    ("HAVE_MEMMOVE", "1"),
    ("HEAP_LIMIT", "20000000"),
    ("PARENS_NEST_LIMIT", "250"),
    ("MATCH_LIMIT", "10000000"),
    ("MATCH_LIMIT_DEPTH", "MATCH_LIMIT"),
    ("MAX_NAME_COUNT", "10000"),
    ("MAX_NAME_SIZE", "128"),
    ("NEWLINE_DEFAULT", "2"),
    ("LINK_SIZE", "2"),
    ("MAX_VARLOOKBEHIND", "255"),
    ("PCRE2_EXPORT", ""),
];

fn main() {
    let folder = "../../ext/pcre/pcre2lib";
    println!("cargo::rerun-if-changed={folder}");
    let mut build = cc::Build::new();
    build.include(folder).warnings(false);
    for (name, value) in SETTINGS {
        build.define(name, value);
    }
    for source in SOURCES {
        build.file(format!("{folder}/pcre2_{source}.c"));
    }
    build.compile("sharp_pcre2");
    entity_tables();
}

/// PHP's entity tables, ext/standard/html_tables.h, which src/html_tables.c reads for `html`.
fn entity_tables() {
    println!("cargo::rerun-if-changed=../../ext/standard/html_tables.h");
    println!("cargo::rerun-if-changed=src/html_tables.c");
    cc::Build::new().include("../../ext/standard").file("src/html_tables.c").warnings(false).compile("sharp_html");
}
