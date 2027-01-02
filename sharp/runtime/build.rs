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

/// The groups PHP lists a timezone of `DateTimeZone::ALL` under.
const GROUPS: [&str; 11] = [
    "Africa/",
    "America/",
    "Antarctica/",
    "Arctic/",
    "Asia/",
    "Atlantic/",
    "Australia/",
    "Europe/",
    "Indian/",
    "Pacific/",
    "UTC",
];

/// Writes the names `timezone_identifiers_list` answers, from the database ext/date compiles in.
fn timezones() {
    let database = "../../ext/date/lib/timezonedb.h";
    println!("cargo::rerun-if-changed={database}");
    let Ok(header) = std::fs::read_to_string(database) else {
        panic!("{database} is not readable");
    };
    // The header holds the database twice, slim and fat, with one index and one header for each zone.
    let block = |start: &str| header.split(start).nth(1).and_then(|rest| rest.split("};").next()).unwrap_or_default();
    let data: Vec<u8> = block("timelib_timezone_db_data_builtin[")
        .split(',')
        .filter_map(|byte| byte.split("0x").nth(1))
        .filter_map(|digits| u8::from_str_radix(digits.trim(), 16).ok())
        .collect();
    let (mut all, mut old) = (Vec::new(), Vec::new());
    for line in block("timezonedb_idx_builtin[").lines() {
        let mut parts = line.split('"');
        let (Some(name), Some(position)) = (parts.nth(1), parts.next().and_then(|rest| rest.split("0x").nth(1))) else {
            continue;
        };
        let Ok(position) = usize::from_str_radix(position.trim_end_matches([' ', '}', ',']), 16) else {
            continue;
        };
        old.push(name);
        if data.get(position + 4) == Some(&1) && GROUPS.iter().any(|group| name.starts_with(group)) {
            all.push(name);
        }
    }
    let written =
        format!("static ALL: [&str; {}] = {all:?};\nstatic ALL_WITH_BC: [&str; {}] = {old:?};\n", all.len(), old.len());
    let out = std::env::var("OUT_DIR").unwrap_or_default();
    assert!(std::fs::write(format!("{out}/timezones.rs"), written).is_ok(), "the build writes its output folder");
}

fn main() {
    timezones();
    transliterations();
    expressions();
    entity_tables();
    multibyte();
    crypts();
    hashes();
    dates();
    optional();
    globbing();
    if is_module() {
        rows();
        println!("cargo::rerun-if-changed=wasm/libc.c");
        println!("cargo::rerun-if-changed=wasm/glob.c");
        part().file("wasm/libc.c").file("wasm/glob.c").flag("-fno-builtin").compile("sharp_libc");
        return;
    }
    memory();
    handles();
    fibers();
    icu();
    curl();
}

/// Whether the runtime is that of a program in WebAssembly, which has no system beneath it.
fn is_module() -> bool {
    std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32")
}

/// A function for each row of rows.txt, for src/wasm/rows.rs, so a module links those its program calls and no table.
fn rows() {
    println!("cargo::rerun-if-changed=rows.txt");
    let table = std::fs::read_to_string("rows.txt").unwrap_or_else(|error| panic!("rows.txt: {error}"));
    let rows: std::collections::BTreeSet<_> = table.lines().filter_map(|line| line.split_once(' ')).collect();
    let mut written = String::new();
    for (name, said) in rows {
        let parts: &[&str] = if said.ends_with(" alone") {
            &["alone! { \"", name, "\" sharp_named_", name, " }\n"]
        } else {
            let kind = if said.ends_with(" caller") { "caller! { \"" } else { "row! { \"" };

            &[
                kind,
                name,
                "\" sharp_row_",
                name,
                " sharp_row_",
                name,
                "_writes sharp_named_",
                name,
                " \"sharp_php_",
                name,
                "\" }\n",
            ]
        };
        written.extend(parts.iter().copied());
    }
    let folder = std::env::var("OUT_DIR").unwrap_or_else(|error| panic!("OUT_DIR: {error}"));
    std::fs::write(format!("{folder}/rows.rs"), written).unwrap_or_else(|error| panic!("{error}"));
}

/// What compiles a part of the runtime that is C's. For WebAssembly it writes bitcode, over the C library of
/// wasm/include, and sharp/bin/wasm-program links it into the runtime's own, so a module holds the functions it calls.
fn part() -> cc::Build {
    let mut build = cc::Build::new();
    if is_module() {
        println!("cargo::rerun-if-changed=wasm/include");
        build.include("wasm/include").flag("-emit-llvm").flag("-nostdlibinc").opt_level_str("z").cargo_metadata(false);
    }

    build
}

/// PCRE2, with its compiler to machine code where the processor is one it writes for.
fn expressions() {
    let folder = "../../ext/pcre/pcre2lib";
    println!("cargo::rerun-if-changed={folder}");
    let mut build = part();
    build.include(folder).warnings(false);
    for (name, value) in SETTINGS.into_iter().filter(|(name, _)| !is_module() || *name != "SUPPORT_JIT") {
        build.define(name, value);
    }
    for source in SOURCES {
        build.file(format!("{folder}/pcre2_{source}.c"));
    }
    build.compile("sharp_pcre2");
}

/// libcurl's stand-in. The runtime holds no more than a weak function that says there is none, and curl/curl.c, in
/// an archive of its own, takes its place in a program that names one of PHP's curl functions.
fn curl() {
    println!("cargo::rerun-if-changed=src/engine/curl_none.c");
    cc::Build::new().file("src/engine/curl_none.c").compile("sharp_curl_none");
}

/// The weak functions that give the parts of the runtime a program can do without, which its own take the place of.
fn optional() {
    for name in ["parts", "icu_none"] {
        println!("cargo::rerun-if-changed=src/engine/{name}.c");
        part().file(format!("src/engine/{name}.c")).compile(&format!("sharp_{name}"));
    }
}

/// ICU, for the functions PHP answers from it. The runtime holds no more than a weak function that says there is none.
/// The archive that takes its place is linked into a program that names one of them, and into the tests where the
/// system has ICU, which `sharp_icu` says.
fn icu() {
    println!("cargo::rerun-if-changed=intl/icu.c");
    println!("cargo::rustc-check-cfg=cfg(sharp_icu)");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let mut shim = cc::Build::new();
    shim.file("intl/icu.c").cargo_metadata(false).warnings(false);
    let Ok(out) = std::env::var("OUT_DIR") else {
        return;
    };
    // A system with no ICU headers builds the runtime without it.
    if shim.try_compile("sharp_intl").is_err() {
        return;
    }
    println!("cargo::rustc-cfg=sharp_icu");
    for argument in [
        "-Wl,--whole-archive".to_owned(),
        format!("{out}/libsharp_intl.a"),
        "-Wl,--no-whole-archive".to_owned(),
        "-licui18n".to_owned(),
        "-licuuc".to_owned(),
    ] {
        println!("cargo::rustc-link-arg-tests={argument}");
    }
}

/// The rules of CLDR's src/iconv/Latin-ASCII.xml that write one character as others, for src/iconv.rs.
fn transliterations() {
    let file = "src/iconv/Latin-ASCII.xml";
    println!("cargo::rerun-if-changed={file}");
    let rules = std::fs::read_to_string(file).unwrap_or_else(|error| panic!("{file}: {error}"));
    let mut table = std::collections::BTreeMap::new();
    for line in rules.lines().filter(|line| !line.starts_with([':', '#', '['])) {
        let Some((from, rest)) = line.split_once(" → ") else {
            continue;
        };
        let (from, to) = (rule_text(from), rule_text(rest));
        let mut letters = from.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            table.entry(letter).or_insert(to);
        }
    }
    let entries: Vec<String> =
        table.iter().map(|(from, to)| format!("('{}', {to:?}),", from.escape_unicode())).collect();
    let written = format!("const TRANSLITERATIONS: &[(char, &str)] = &[{}];\n", entries.concat());
    let folder = std::env::var("OUT_DIR").unwrap_or_else(|error| panic!("OUT_DIR: {error}"));
    std::fs::write(format!("{folder}/transliterations.rs"), written).unwrap_or_else(|error| panic!("{error}"));
}

/// One side of a rule, up to its `;`: quotes hold text as it is, `''` is a quote, and `\\` takes the next letter.
fn rule_text(side: &str) -> String {
    let mut written = String::new();
    let mut quoted = false;
    let mut letters = side.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\'' if letters.next_if_eq(&'\'').is_some() => written.push('\''),
            '\'' => quoted = !quoted,
            _ if quoted => written.push(letter),
            ';' => break,
            '\\' => match letters.next() {
                Some('u') => {
                    let code: String = letters.by_ref().take(4).collect();
                    written.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32));
                }
                next => written.extend(next),
            },
            _ if letter.is_whitespace() => {}
            _ => written.push(letter),
        }
    }

    written
}

/// ext/date's timelib, the files ext/date/config0.m4 names, and what php_date.c asks of it, src/engine/date.c.
fn dates() {
    let folder = "../../ext/date/lib";
    println!("cargo::rerun-if-changed={folder}");
    let mut build = part();
    build.include(folder).warnings(false).flag("-fwrapv");
    for name in ["HAVE_STDINT_H", "HAVE_STDIO_H", "HAVE_STDLIB_H", "HAVE_STRING_H", "HAVE_UNISTD_H"] {
        build.define(name, "1");
    }
    // Without it timelib reads a timestamp as a `long`, which has 32 bits in WebAssembly.
    if is_module() {
        build.define("HAVE_STRTOLL", "1");
    }
    let sources = [
        "astro",
        "dow",
        "parse_date",
        "parse_tz",
        "parse_posix",
        "timelib",
        "tm2unixtime",
        "unixtime2tm",
        "parse_iso_intervals",
        "interval",
    ];
    for source in sources {
        build.file(format!("{folder}/{source}.c"));
    }
    build.file("src/engine/date.c").compile("sharp_date");
}

/// The files of ext/hash that hold its algorithms, but for those hash.c, its PHP functions, is in.
const HASHES: [&str; 17] = [
    "hash_adler32",
    "hash_crc32",
    "hash_fnv",
    "hash_gost",
    "hash_haval",
    "hash_joaat",
    "hash_md",
    "hash_murmur",
    "hash_ripemd",
    "hash_sha",
    "hash_sha3",
    "hash_snefru",
    "hash_tiger",
    "hash_whirlpool",
    "hash_xxhash",
    "murmur/PMurHash",
    "murmur/PMurHash128",
];

/// ext/hash's algorithms, as ext/hash/config.m4 compiles them, and the MD5 and SHA-1 of ext/standard they name.
fn hashes() {
    let folder = "../../ext/hash";
    let sha3 = format!("{folder}/sha3/generic64lc");
    println!("cargo::rerun-if-changed={folder}");
    let out = std::env::var("OUT_DIR").unwrap_or_default();
    let mut build = part();
    build.include("src/engine").include(folder).include(&sha3).include("../..").include("../../ext/standard");
    build.warnings(false).flag("-include").flag("src/engine/engine.h").flag("-include").flag("src/engine/hash.h");
    for excluded in ["KeccakP200_excluded", "KeccakP400_excluded", "KeccakP800_excluded"] {
        build.define(excluded, None);
    }
    for source in HASHES {
        build.file(format!("{folder}/{source}.c"));
    }
    build.file("src/engine/hash.c");
    // Keccak's own files include nothing of PHP's, and their names would clash with the engine's.
    let mut keccak = part();
    keccak.include(&sha3).warnings(false);
    for excluded in ["KeccakP200_excluded", "KeccakP400_excluded", "KeccakP800_excluded"] {
        keccak.define(excluded, None);
    }
    keccak.file(format!("{sha3}/KeccakHash.c")).file(format!("{sha3}/KeccakSponge.c"));
    keccak.file(format!("{sha3}/KeccakP-1600-opt64.c"));
    // ext/standard holds each digest in a file with its PHP functions, which need the engine, so only what follows
    // them is compiled.
    for (name, after) in [("md5", "#include <string.h>"), ("sha1", "static void SHA1Transform(uint32_t[5]")] {
        let source = format!("../../ext/standard/{name}.c");
        println!("cargo::rerun-if-changed={source}");
        let text = std::fs::read_to_string(&source).unwrap_or_default();
        let kept = text.find(after).map_or("", |at| &text[at..]);
        assert!(!kept.is_empty(), "{source} no longer holds `{after}`");
        let written = format!("{out}/{name}.c");
        let digest = format!("#include <string.h>\n#include \"{name}.h\"\n{kept}");
        assert!(std::fs::write(&written, digest).is_ok(), "the build writes its output folder");
        build.file(written);
    }
    build.compile("sharp_hash");
    keccak.compile("sharp_keccak");
}

/// PHP's stack switches, Zend/asm, under names of their own, since a server links them beside PHP's engine.
fn fibers() {
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    let format = if target("CARGO_CFG_TARGET_VENDOR") == "apple" { "macho" } else { "elf" };
    let processor = match target("CARGO_CFG_TARGET_ARCH").as_str() {
        "x86_64" => "x86_64_sysv",
        "aarch64" => "arm64_aapcs",
        _ => return,
    };
    let mut build = cc::Build::new();
    for name in ["make", "jump"] {
        let source = format!("../../Zend/asm/{name}_{processor}_{format}_gas.S");
        println!("cargo::rerun-if-changed={source}");
        let symbol = format!("{name}_fcontext");
        // Mach-O writes a C name with `_` before it.
        let written = if format == "macho" { format!("_{symbol}") } else { symbol };
        let renamed =
            if format == "macho" { format!("_sharp_{name}_fcontext") } else { format!("sharp_{name}_fcontext") };
        build.define(&written, renamed.as_str()).file(source);
    }
    build.compile("sharp_fibers");
}

/// The `memcpy`, `memmove`, `memset` and `memcmp` a program on musl links in place of musl's. A build on another C library
/// names each with `sharp_` in front, so it keeps its own and tests can call these. x86-64 takes bionic's copies and fills
/// and StringZilla's `sz_order`, and arm64 Arm Optimized Routines.
fn memory() {
    for folder in ["memory", "bionic", "stringzilla", "optimized-routines"] {
        println!("cargo::rerun-if-changed={folder}");
    }
    let target = |name: &str| std::env::var(name).unwrap_or_default();
    let processor = target("CARGO_CFG_TARGET_ARCH");
    if target("CARGO_CFG_TARGET_OS") != "linux" || !matches!(processor.as_str(), "x86_64" | "aarch64") {
        return;
    }
    let mut build = cc::Build::new();
    build.warnings(false);
    if target("CARGO_CFG_TARGET_ENV") == "musl" {
        for name in ["memcpy", "memmove", "memset", "memcmp"] {
            build.define(&format!("sharp_{name}"), name);
        }
    }
    if processor == "aarch64" {
        for name in ["memcpy", "memmove", "memset", "memcmp"] {
            build.define(&format!("__{name}_aarch64"), format!("sharp_{name}").as_str());
        }
        build.files(["memcpy", "memset", "memcmp"].map(|name| format!("optimized-routines/{name}.S")));
    } else {
        build.include("bionic").include("stringzilla/include");
        build.define("MEMMOVE", "sharp_bionic_memmove").define("memset_generic", "sharp_bionic_memset");
        build.define("ALIAS_SYMBOL(alias, original)", "");
        build.define("SZ_DYNAMIC_DISPATCH", "0").define("SZ_USE_WESTMERE", "1");
        build.define("SZ_USE_HASWELL", "1").define("SZ_USE_SKYLAKE", "1");
        build.files(["memory/x86_64.c", "memory/x86_64.S"]);
        build.files(["memmove", "memset"].map(|name| format!("bionic/sse2-{name}-slm.S")));
    }
    build.compile("sharp_memory");
}

/// The list of the numbers PHP gives its objects, which compiled code reads as a thread local of C's.
fn handles() {
    println!("cargo::rerun-if-changed=src/handles.c");
    cc::Build::new().file("src/handles.c").compile("sharp_handles");
}

/// The hashes PHP's `crypt` compiles, ext/standard/crypt_*.c, over the header of src/engine in place of the engine's.
/// Its MD5 one is src/password.rs's.
fn crypts() {
    let folder = "../../ext/standard";
    let mut build = part();
    build.include("src/engine").include(folder).warnings(false).flag("-include").flag("src/engine/engine.h");
    build.file("src/engine/crypt_des.c");
    let renamed = [
        "php_crypt_blowfish_rn",
        "php_sha256_crypt_r",
        "php_sha512_crypt_r",
        "php_sha256_crypt",
        "php_sha512_crypt",
        "_crypt_extended_init",
        "_crypt_extended_r",
        "__php_stpncpy",
    ];
    for name in renamed {
        build.define(name, format!("sharp_{name}").as_str());
    }
    for name in ["crypt_blowfish", "crypt_sha256", "crypt_sha512", "crypt_freesec"] {
        println!("cargo::rerun-if-changed={folder}/{name}.c");
        build.file(format!("{folder}/{name}.c"));
    }
    build.compile("sharp_crypt");
}

/// PHP's `glob`, main/php_glob.c, over the header of src/engine in place of the engine's. A system's `glob` takes
/// other flags, so none is called.
fn globbing() {
    println!("cargo::rerun-if-changed=../../main/php_glob.c");
    println!("cargo::rerun-if-changed=../../main/php_glob.h");
    println!("cargo::rerun-if-changed=src/engine");
    let mut build = part();
    build.include("src/engine").warnings(false).flag("-include").flag("src/engine/engine.h");
    build.define("php_glob", "sharp_engine_glob").define("php_globfree", "sharp_engine_globfree");
    build.file("../../main/php_glob.c").compile("sharp_glob");
}

/// PHP's entity tables, ext/standard/html_tables.h, which src/html_tables.c reads for `html`.
fn entity_tables() {
    println!("cargo::rerun-if-changed=../../ext/standard/html_tables.h");
    println!("cargo::rerun-if-changed=src/html_tables.c");
    part().include("../../ext/standard").file("src/html_tables.c").warnings(false).compile("sharp_html");
}

/// PHP's libmbfl, ext/mbstring/libmbfl, and its case conversion, over the headers of src/mbfl/include in place of the
/// engine's.
fn multibyte() {
    let folder = "../../ext/mbstring";
    println!("cargo::rerun-if-changed={folder}");
    println!("cargo::rerun-if-changed=src/mbfl");
    let mut build = part();
    build.include("src/mbfl/include").include(folder).include(format!("{folder}/libmbfl"));
    build.include(format!("{folder}/libmbfl/mbfl")).warnings(false).define("HAVE_STRICMP", "1");
    build.define("HAVE_STRCASECMP", "1");
    for group in ["mbfl", "filters", "nls"] {
        let mut sources: Vec<_> = std::fs::read_dir(format!("{folder}/libmbfl/{group}"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "c"))
            .collect();
        sources.sort();
        build.files(sources);
    }
    build.file("src/mbfl/case.c").file("src/mbfl/convert.c").compile("sharp_mbfl");
}
