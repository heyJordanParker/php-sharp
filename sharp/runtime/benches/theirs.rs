//! Times the Rust twin of each of PHP's functions: the same work with the standard library, or with the crate a Rust
//! developer would use.

// A benchmark stops at the first input that fails.
#![allow(clippy::expect_used, clippy::unwrap_used)]
// Its inputs are literal arithmetic.
#![allow(clippy::big_endian_bytes, clippy::float_arithmetic, clippy::modulo_arithmetic, clippy::trivial_regex)]

use argon2::Algorithm;
use argon2::Argon2;
use argon2::Params;
use argon2::PasswordHasher;
use argon2::PasswordVerifier;
use argon2::Version;
use argon2::password_hash::phc::PasswordHash;
use chacha20poly1305::KeyInit;
use chacha20poly1305::XChaCha20Poly1305;
use chacha20poly1305::XNonce;
use chacha20poly1305::aead::Aead;
use chacha20poly1305::aead::Payload;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write;
use std::fs::File;
use std::fs::OpenOptions;
use std::hint::black_box;
use std::io::Read;
use std::io::Write as _;
use std::net::IpAddr;
use std::path::Path;
use std::rc::Rc;
use std::str::FromStr;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bigdecimal::BigDecimal;
use bigdecimal::RoundingMode as Rounding;
use email_address::EmailAddress;
use indexmap::IndexMap;
use percent_encoding::AsciiSet;
use percent_encoding::NON_ALPHANUMERIC;
use percent_encoding::percent_decode;
use percent_encoding::percent_encode;
use serde::de::IgnoredAny;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;
// Linking sharp-runtime gives the twins its allocator, so they allocate as fast as ours.
use sharp_runtime::Scalar;
use subtle::ConstantTimeEq;
use unicode_normalization::UnicodeNormalization;
use url::Url;

mod measure;

use measure::SHORT;
use measure::batch;
use measure::case;
use measure::flag;
use measure::joined;

/// Times `$call`, with `$bytes` the bytes of its answer `$value`.
macro_rules! answered {
    ($name:literal, $size:expr, |$value:ident| $bytes:expr, $call:expr) => {{
        let $value = $call;
        let bytes: Vec<u8> = $bytes;
        case($name, $size, Some(&bytes), || $call);
    }};
}

const RAW: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

fn text(value: impl ToString) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// `value` rounded to `places` decimals as PHP's `round` does, which looks how near a half the scaled value is before
/// it trusts the whole number next to it.
fn round(value: f64, places: usize) -> f64 {
    const SHIFT: f64 = 4_503_599_627_370_496.0;
    const POWERS: [f64; 8] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7];
    let exponent = POWERS[places];
    let size = (value * exponent).abs();
    let whole = (size + SHIFT) - SHIFT;
    let margin = size * 1e-15;
    if size < 1e14 && (size - whole).abs() < 0.5 - margin {
        whole.copysign(value) / exponent
    } else {
        (value * exponent).round() / exponent
    }
}

fn space(byte: &u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0 | 0x0B)
}

fn rtrim(data: &[u8]) -> &[u8] {
    &data[..data.iter().rposition(|byte| !space(byte)).map_or(0, |last| last + 1)]
}

fn trim(data: &[u8]) -> &[u8] {
    let data = rtrim(data);

    &data[data.iter().position(|byte| !space(byte)).unwrap_or(data.len())..]
}

fn addcslashes(data: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(data.len() * 2);
    for &byte in data {
        if byte.is_ascii_lowercase() {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }

    escaped
}

fn bccomp(first: &str, second: &str) -> std::cmp::Ordering {
    let parts = |number: &str| {
        let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
        let mut digits = [b'0'; 2];
        for (digit, &byte) in digits.iter_mut().zip(fraction.as_bytes()) {
            *digit = byte;
        }

        (whole.trim_start_matches('0').to_owned(), digits)
    };
    let (first, second) = (parts(first), parts(second));

    first.0.len().cmp(&second.0.len()).then_with(|| first.cmp(&second))
}

fn boolean(value: &[u8]) -> Option<bool> {
    let value = trim(value);
    let is = |word: &str| value.eq_ignore_ascii_case(word.as_bytes());
    if is("1") || is("true") || is("on") || is("yes") {
        Some(true)
    } else if value.is_empty() || is("0") || is("false") || is("off") || is("no") {
        Some(false)
    } else {
        None
    }
}

fn hostname(name: &str) -> bool {
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

fn intval(value: &str) -> i64 {
    let value = value.trim_start();
    let sign = usize::from(value.starts_with(['-', '+']));
    let end = value[sign..].find(|c: char| !c.is_ascii_digit()).map_or(value.len(), |end| sign + end);

    value[..end].parse().unwrap_or(0)
}

/// Where each match of `regex` starts and ends.
fn found<'subject>(
    regex: &'subject pcre2::bytes::Regex,
    subject: &'subject [u8],
) -> impl Iterator<Item = (usize, usize)> + 'subject {
    regex.find_iter(subject).map(|found| {
        let found = found.expect("the pattern matches without an error");

        (found.start(), found.end())
    })
}

fn pcre2_split<'subject>(regex: &pcre2::bytes::Regex, subject: &'subject [u8]) -> Vec<&'subject [u8]> {
    let mut from = 0;
    let mut parts = Vec::new();
    for (start, end) in found(regex, subject) {
        parts.push(&subject[from..start]);
        from = end;
    }
    parts.push(&subject[from..]);

    parts
}

fn pcre2_replace(regex: &pcre2::bytes::Regex, replacement: &[u8], subject: &[u8]) -> Vec<u8> {
    let mut from = 0;
    let mut replaced = Vec::with_capacity(subject.len());
    for (start, end) in found(regex, subject) {
        replaced.extend_from_slice(&subject[from..start]);
        replaced.extend_from_slice(replacement);
        from = end;
    }
    replaced.extend_from_slice(&subject[from..]);

    replaced
}

fn jit(pattern: &str) -> pcre2::bytes::Regex {
    pcre2::bytes::RegexBuilder::new().jit(true).build(pattern).expect("the pattern compiles")
}

/// The code of a format and its count, which the `pack` and `unpack` twins read as ours do.
fn entry(format: &str) -> (u8, usize) {
    let (code, count) = format.split_at(1);
    let count = if count.is_empty() { 1 } else { count.parse().expect("the count is a number") };

    (code.as_bytes()[0], count)
}

/// The functions of a file, on one of 18 bytes and one of 4 kB.
fn file_cases() {
    for (size, data) in [("short", SHORT.to_vec()), ("long", measure::long())] {
        let path = format!("/tmp/sharp-runtime-bench-{size}-{}", measure::part().0);
        let other = format!("{path}.copy");
        answered!("file_put_contents", size, |v| text(v.unwrap()), {
            std::fs::write(&path, black_box(&data)).map(|()| data.len())
        });
        answered!("file_get_contents", size, |v| v.unwrap(), std::fs::read(black_box(&path)));
        answered!("file_exists", size, |v| flag(v).to_vec(), Path::new(black_box(&path)).exists());
        answered!("is_readable", size, |v| flag(v).to_vec(), File::open(black_box(&path)).is_ok());
        answered!("is_writable", size, |v| flag(v).to_vec(), {
            OpenOptions::new().write(true).open(black_box(&path)).is_ok()
        });
        answered!("realpath", size, |v| v.unwrap(), {
            std::fs::canonicalize(black_box(&path)).map(|found| found.into_os_string().into_encoded_bytes())
        });
        answered!("copy", size, |v| flag(v).to_vec(), std::fs::copy(black_box(&path), &other).is_ok());
        let mut made = 0u64;
        case("tempnam", size, None, || {
            made += 1;
            let name = format!("/tmp/sharp-{}-{made}", std::process::id());
            File::create_new(&name).and_then(|_| std::fs::remove_file(&name))
        });
        for made in [path, other] {
            drop(std::fs::remove_file(made));
        }
    }
}

fn json_cases() {
    let record = r#"{"name":"Hello, PHP# world!","id":42,"tags":["a","b"],"ratio":0.5,"ok":true}"#;
    for (size, text) in [("short", record.to_owned()), ("long", format!("[{}]", vec![record; 100].join(",")))] {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        answered!("json_encode", size, |v| v.unwrap().into_bytes(), serde_json::to_string(black_box(&value)));
        case("json_decode", size, None, || serde_json::from_str::<serde_json::Value>(black_box(&text)));
        case("storedValue", size, None, || serde_json::to_value(black_box(&value)));
        answered!("json_validate", size, |v| flag(v).to_vec(), {
            serde_json::from_str::<IgnoredAny>(black_box(&text)).is_ok()
        });
    }
}

fn process_cases() {
    let folder = format!("/tmp{}", "/../tmp".repeat(30));
    for (size, folder, value) in [("short", "/tmp".to_owned(), "a".to_owned()), ("long", folder, "a".repeat(100))] {
        answered!("chdir", size, |v| flag(v).to_vec(), std::env::set_current_dir(black_box(&folder)).is_ok());
        case("putenv", size, Some(flag(true)), || {
            // SAFETY: a benchmark runs one thread.
            unsafe { std::env::set_var("BENCH_SET", black_box(&value)) }
        });
    }
    case("gethostname", "short", None, || {
        let mut name = [0u8; 256];
        // SAFETY: the call writes at most the buffer's length.
        let got = unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) };
        let length = name.iter().position(|&byte| byte == 0).unwrap_or_default();

        (got == 0).then(|| name[..length].to_vec())
    });
}

fn zone_cases() {
    let at = jiff::Timestamp::from_second(1_798_113_600).unwrap_or_default();
    for (size, name) in [("short", "UTC"), ("long", "America/Argentina/Buenos_Aires")] {
        answered!("timezone_offset_get", size, |v| text(i64::from(v)), {
            jiff::tz::TimeZone::get(black_box(name))
                .map(|zone| zone.to_offset(black_box(at)).seconds())
                .unwrap_or_default()
        });
        answered!("timezone_transitions_get", size, |v| flag(v).to_vec(), {
            jiff::tz::TimeZone::get(black_box(name))
                .is_ok_and(|zone| zone.following(jiff::Timestamp::MIN).next().is_some())
        });
    }
    answered!("timezone_identifiers_list", "short", |v| joined(&v), {
        jiff::tz::db().available().map(|name| name.as_str().as_bytes().to_vec()).collect::<Vec<_>>()
    });
}

fn date_cases() {
    let long = "%a, %d %b %Y %H:%M:%S|".repeat(20);
    for (size, format) in [("short", "%a, %d %b %Y %H:%M:%S GMT"), ("long", long.as_str())] {
        answered!("gmdate", size, |v| v.into_bytes(), {
            let time = chrono::DateTime::from_timestamp(black_box(1_798_113_600), 0).unwrap_or_default();
            time.format(black_box(format)).to_string()
        });
    }
}

fn converters() {
    for (size, count) in [("short", 1), ("long", 200)] {
        let text = "Héllo, PHP# wörld! 世界 ".repeat(count);
        let spaced = format!("{text}{text}");
        case("iconv", size, None, || black_box(&text).encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>());
        case("iconv_strlen", size, None, || black_box(&text).chars().count());
        case("iconv_substr", size, None, || black_box(&text).chars().skip(7).take(8).collect::<String>());
        case("mb_detect_encoding", size, None, || std::str::from_utf8(black_box(text.as_bytes())).map(|_| "UTF-8"));
        case("mb_convert_case", size, None, || {
            black_box(&text)
                .split_inclusive(' ')
                .map(|word| {
                    let mut letters = word.chars();
                    let first = letters.next().map(char::to_uppercase);
                    first.into_iter().flatten().chain(letters.flat_map(char::to_lowercase)).collect::<String>()
                })
                .collect::<String>()
        });
        case("mb_ucfirst", size, None, || {
            let mut letters = black_box(&text).chars();
            let first = letters.next().map(char::to_uppercase);
            first.into_iter().flatten().chain(letters).collect::<String>()
        });
        case("mb_strwidth", size, None, || {
            black_box(&text).chars().map(|letter| if letter < '\u{1100}' { 1 } else { 2 }).sum::<usize>()
        });
        case("mb_strimwidth", size, None, || {
            let cut: String = black_box(&text).chars().take(12 * count - 3).collect();
            format!("{cut}...")
        });
        case("mb_strcut", size, None, || {
            let bytes = black_box(spaced.as_bytes());
            String::from_utf8_lossy(&bytes[1..17]).into_owned()
        });
        let query = "name=Caf%C3%A9+menu&tags[]=a&tags[]=b&page=2&".repeat(count.min(50));
        case("parse_str", size, None, || {
            let decoded =
                |text: &str| percent_decode(text.replace('+', " ").as_bytes()).decode_utf8_lossy().into_owned();
            let mut read = IndexMap::<String, Value>::new();
            for (name, value) in black_box(&query).split('&').filter_map(|pair| pair.split_once('=')) {
                let (mut name, value) = (decoded(name), Value::String(decoded(value)));
                if !name.ends_with("[]") {
                    read.insert(name, value);
                    continue;
                }
                name.truncate(name.len() - 2);
                if let Value::Array(values) = read.entry(name).or_insert_with(|| Value::Array(Vec::new())) {
                    values.push(value);
                }
            }

            read
        });
    }
    for (size, count) in [("short", 8), ("long", 1000)] {
        let digits = "7".repeat(count);
        case("ctype_digit", size, None, || black_box(&digits).bytes().all(|byte| byte.is_ascii_digit()));
    }
    case("date", "short", None, || {
        let time = chrono::DateTime::from_timestamp(black_box(1_798_113_600), 0).unwrap_or_default();
        time.format(black_box("%Y-%m-%d %H:%M:%S")).to_string()
    });
    case("date_default_timezone_get", "short", None, || black_box("UTC").to_owned());
    case("mb_internal_encoding", "short", None, || black_box("UTF-8"));
    let last = std::cell::Cell::new(None::<u8>);
    case("preg_last_error", "short", None, || black_box(&last).get());
    case("preg_last_error_msg", "short", None, || black_box(&last).get().map_or("No error", |_| "Internal error"));
    case("extension_loaded", "short", None, || {
        ["ctype", "date", "json"].iter().any(|name| name.eq_ignore_ascii_case(black_box("ctype")))
    });
    case("getrusage", "short", None, || {
        // SAFETY: an all zero `rusage` is valid.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: `usage` is a `rusage` the call writes.
        unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut usage) };
        usage.ru_maxrss
    });
}

fn named_cases() {
    let parents: IndexMap<&str, &str> = [("benchchild", "benchbase"), ("benchshape", "")].into_iter().collect();
    case("filter_var", "short", None, || email_address::EmailAddress::is_valid(black_box("user@example.com")));
    case("microtime", "short", None, || {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_secs_f64())
    });
    case("is_a", "short", None, || parents.get(black_box("benchchild")));
    case("is_subclass_of", "short", None, || parents.get(black_box("benchchild")));
    case("interface_exists", "short", None, || parents.contains_key(black_box("benchshape")));
    case("class_implements", "short", None, || {
        parents.get(black_box("benchchild")).map(|parent| vec![parent.to_string()])
    });
    case("is_iterable", "short", None, || black_box(&Some([1])).is_some());
    case("ob_get_level", "short", None, || black_box(0i64));
    case("ctype_alpha", "short", None, || black_box("Sharp").bytes().all(|byte| byte.is_ascii_alphabetic()));
    case("ctype_upper", "short", None, || black_box("SHARP").bytes().all(|byte| byte.is_ascii_uppercase()));
    case("ctype_xdigit", "short", None, || black_box("c0ffee").bytes().all(|byte| byte.is_ascii_hexdigit()));
    case("ctype_space", "short", None, || black_box(" \t\n").bytes().all(|byte| byte.is_ascii_whitespace()));
    case("lcfirst", "short", None, || {
        let mut text = black_box("Hello").to_owned();
        text[..1].make_ascii_lowercase();
        text
    });
    case("stripcslashes", "short", None, || black_box("a\\tb\\n").replace("\\t", "\t").replace("\\n", "\n"));
    case("ip2long", "short", None, || black_box("192.168.10.1").parse::<std::net::Ipv4Addr>().map(u32::from));
    case("inet_ntop", "short", None, || std::net::Ipv4Addr::from(black_box([192, 168, 10, 1])).to_string());
    case("count_chars", "short", None, || {
        let mut held = [false; 256];
        for byte in black_box("Hello, PHP# world!").bytes() {
            held[usize::from(byte)] = true;
        }
        (0..=255u8).filter(|&byte| held[usize::from(byte)]).collect::<Vec<u8>>()
    });
    case("strtotime", "short", None, || {
        chrono::NaiveDateTime::parse_from_str(black_box("2027-01-01 00:00:00"), "%Y-%m-%d %H:%M:%S")
    });
    case("posix_geteuid", "short", None, || {
        // SAFETY: the call takes nothing.
        unsafe { libc::geteuid() }
    });
    case("array_first", "short", None, || black_box(&[1i64]).first().copied());
}

fn text_cases() {
    let record = "name,\"Hello, PHP#\",42".to_owned();
    let path = format!("/srv/{}app/report.tar.gz", "folder/".repeat(100));
    for (size, record, path) in [
        ("short", record.clone(), "/srv/app/report.tar.gz".to_owned()),
        ("long", [record.as_str(); 100].join(","), path),
    ] {
        answered!("str_getcsv", size, |v| v, {
            let mut reader = csv::ReaderBuilder::new().has_headers(false).from_reader(black_box(record.as_bytes()));
            let mut row = csv::ByteRecord::new();
            let read = reader.read_byte_record(&mut row);
            read.map(|_| joined(&row.iter().collect::<Vec<_>>())).unwrap_or_default()
        });
        answered!(
            "pathinfo",
            size,
            |v| v.to_vec(),
            std::path::Path::new(black_box(&path))
                .extension()
                .map_or(&b""[..], |extension| extension.as_encoded_bytes())
        );
        answered!("is_dir", size, |v| flag(v).to_vec(), std::path::Path::new(black_box(&path)).is_dir());
    }
}

fn stream_cases() {
    use std::io::BufRead;
    use std::io::Seek;
    use std::io::Write;

    let path = std::env::temp_dir().join(format!("sharp-runtime-bench-{}", measure::part().0));
    for (size, lines) in [("short", 1), ("long", 100)] {
        let text = b"Hello, PHP# world!\n".repeat(lines);
        case("fgets", size, Some(&text), || {
            let open = std::fs::File::options().read(true).write(true).create(true).truncate(true).open(&path);
            let Ok(mut file) = open else {
                return 0;
            };
            let written = std::fs::remove_file(&path).and_then(|()| file.write_all(black_box(&text)));
            if written.and_then(|()| file.rewind()).is_err() {
                return 0;
            }

            std::io::BufReader::new(file).split(b'\n').map(|line| line.map_or(0, |line| line.len() + 1)).sum::<usize>()
        });
    }
    case("proc_open", "short", None, || {
        std::process::Command::new(black_box("true"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .status()
    });
}

/// `text` with `cased` applied to its first character.
fn first_cased<Cased>(text: &str, cased: impl Fn(char) -> Cased) -> String
where
    Cased: Iterator<Item = char>,
{
    let mut rest = text.chars();
    let mut first: String = rest.next().map(cased).into_iter().flatten().collect();
    first.push_str(rest.as_str());
    first
}

/// `text` with the first letter of each word in uppercase and the rest in lowercase.
fn title_cased(text: &str) -> String {
    let mut titled = String::with_capacity(text.len());
    let mut within = false;
    for character in text.chars() {
        if within {
            titled.extend(character.to_lowercase());
        } else {
            titled.extend(character.to_uppercase());
        }
        within = character.is_alphabetic();
    }
    titled
}

const KEY: &[u8; 32] = b"kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";
const NONCE: &[u8; 24] = b"nnnnnnnnnnnnnnnnnnnnnnnn";
const FIELD: &[u8] = b"App.User.token";

/// The natives the native compiler writes itself, which `sharp/bin/native-speed` times. Each names a class, and one a
/// property of it, by text. Rust reads neither by itself, so its twin is what its reflection crates do: a registry that
/// finds a class by its name, and a property's place by its name in the class.
fn compiled_cases() {
    let properties = |names: &[&str]| names.iter().enumerate().map(|(at, name)| ((*name).to_owned(), at)).collect();
    let fields: Vec<String> = (0..20).map(|at| format!("field{at}")).collect();
    let fields: Vec<&str> = fields.iter().map(String::as_str).collect();
    let classes: HashMap<&str, HashMap<String, usize>> =
        [("App\\Few", properties(&["id", "name"])), ("App\\Many", properties(&fields))].into_iter().collect();
    let backings: HashMap<&str, &str> = [("App\\Id", "int"), ("App\\Email", "string")].into_iter().collect();
    let few = ["App\\FewKind0".to_owned(), "App\\FewKind1".to_owned()];
    let many: Vec<String> = (0..20).map(|at| format!("App\\ManyKind{at}")).collect();
    let families: HashMap<&str, Vec<&str>> = [
        ("App\\Few", few.iter().map(String::as_str).collect()),
        ("App\\Many", many.iter().map(String::as_str).collect()),
    ]
    .into_iter()
    .collect();
    let mut values = [7i64; 20];
    for (size, class, property, backed) in
        [("short", "App\\Few", "id", "App\\Id"), ("long", "App\\Many", "field19", "App\\Email")]
    {
        let place = || classes.get(black_box(class)).and_then(|class| class.get(black_box(property))).copied();
        case("readProperty", size, None, || place().map(|at| black_box(&values)[at]));
        let mut written = 0;
        case("fill", size, None, || {
            written += 1;
            if let Some(at) = place() {
                black_box(&mut values)[at] = written;
            }
        });
        case("backingType", size, None, || backings.get(black_box(backed)).copied());
        case("variants", size, None, || families.get(black_box(class)).cloned());
    }
}

fn deflated(data: &[u8]) -> Vec<u8> {
    let mut packed = ZlibEncoder::new(Vec::new(), Compression::default());

    packed.write_all(data).and_then(|()| packed.finish()).unwrap_or_default()
}

fn inflated(packed: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    let read = ZlibDecoder::new(packed).read_to_end(&mut data);

    read.map(|_| data).unwrap_or_default()
}

fn main() {
    compiled_cases();
    stream_cases();
    file_cases();
    text_cases();
    date_cases();
    zone_cases();
    process_cases();
    json_cases();
    converters();
    named_cases();
    let long = measure::long();
    let spaced = [&[b' '; 512][..], &long, &[b' '; 512][..]].concat();
    let commas = "abcdefgh,".repeat(1000);
    let digits = "1234567890".repeat(10);
    let (first, second) = (format!("{digits}.50"), format!("{digits}.25"));
    let long_path = format!("/tmp/{}", "a".repeat(200));
    let label = "a".repeat(60);
    let domain = "b".repeat(60);
    let long_host = format!("{label}.{label}.{label}.{label}.com");
    let long_email = format!("{label}@{domain}.{domain}.com");
    let long_url = format!("http://user:pw@example.com:8080/{}?q={}#f", "path/".repeat(100), "v".repeat(1500));
    let numbers: Vec<i64> = (0..10_000).map(|n| (n * 7919) % 10_007).collect();
    let arguments: Vec<i64> = (0..50).collect();
    let values: Vec<i32> = (0..100).collect();
    let pieces: Vec<&[u8]> = vec![b"abcdefgh"; 1000];
    let (commas_at, o, word) = (jit(r",\s*"), jit("o"), jit(r"(w\w+)!"));
    let (every_word, last_bang) = (jit(r"(\w+)!"), jit(r"!\z"));
    let commas_regex = regex::bytes::Regex::new(r",\s*").expect("the pattern compiles");
    let o_regex = regex::bytes::Regex::new("o").expect("the pattern compiles");
    let word_regex = regex::bytes::Regex::new(r"(?-u)(w\w+)!").expect("the pattern compiles");
    // `preg_split` and `preg_test` look their pattern up by its text on each call, so their twins do too.
    let compiled = HashMap::from([(r"/,\s*/", &commas_at), (r"/(w\w+)!/", &word)]);
    let compiled_regex = HashMap::from([(r"/,\s*/", &commas_regex), (r"/(w\w+)!/", &word_regex)]);

    for (size, data) in [("short", SHORT), ("long", long.as_slice())] {
        let string = std::str::from_utf8(data).expect("the input is ASCII");
        let encoded = STANDARD.encode(data);
        let raw = percent_encode(data, RAW).to_string();
        let packed = deflated(data);
        answered!("gzcompress", size, |v| inflated(&v), deflated(black_box(data)));
        answered!("gzuncompress", size, |v| v, inflated(black_box(&packed)));
        answered!("base64_encode", size, |v| v.into_bytes(), STANDARD.encode(black_box(data)));
        answered!("base64_decode", size, |v| v.unwrap(), STANDARD.decode(black_box(encoded.as_bytes())));
        answered!("hash", size, |v| v.into_bytes(), hex::encode(Sha256::digest(black_box(data))));
        answered!("hash_equals", size, |v| flag(v).to_vec(), bool::from(black_box(data).ct_eq(black_box(data))));
        // The twin is the same crate with the same options, which a Rust developer would use.
        let argon2 = Argon2::default();
        let options = Params::new(64 * 1024, 4, 1, Some(32)).expect("the options are in range");
        let writer = Argon2::new(Algorithm::Argon2id, Version::V0x13, options);
        let hashed: PasswordHash =
            writer.hash_password_with_salt(data, b"0123456789abcdef").expect("the input is hashed");
        case("password_hash", size, None, || {
            let mut salt = [0; 16];
            getrandom::fill(&mut salt).expect("the system gives random bytes");
            let hash: PasswordHash =
                writer.hash_password_with_salt(black_box(data), &salt).expect("the input is hashed");
            hash.to_string()
        });
        answered!(
            "password_verify",
            size,
            |v| flag(v).to_vec(),
            argon2.verify_password(black_box(data), &hashed).is_ok()
        );
        let cipher = XChaCha20Poly1305::new(&(*KEY).into());
        let message = |msg| Payload { msg, aad: FIELD };
        let sealed = cipher.encrypt(&XNonce::from(*NONCE), message(data)).expect("the input is encrypted");
        answered!("sodium_crypto_aead_xchacha20poly1305_ietf_encrypt", size, |v| v, {
            let cipher = XChaCha20Poly1305::new(&(*KEY).into());
            cipher.encrypt(&XNonce::from(*NONCE), message(black_box(data))).expect("the input is encrypted")
        });
        answered!("sodium_crypto_aead_xchacha20poly1305_ietf_decrypt", size, |v| v, {
            let cipher = XChaCha20Poly1305::new(&(*KEY).into());
            cipher.decrypt(&XNonce::from(*NONCE), message(black_box(&sealed))).expect("the input is decrypted")
        });
        answered!("strlen", size, |v| text(v), black_box(data).len());
        answered!("substr", size, |v| v.to_vec(), &black_box(data)[7..data.len() - 1]);
        answered!("str_starts_with", size, |v| flag(v).to_vec(), black_box(data).starts_with(b"Hello"));
        answered!("str_ends_with", size, |v| flag(v).to_vec(), black_box(data).ends_with(b"world!"));
        let first = |data: &[u8]| data.first().copied().map_or(0, i64::from);
        batch("ord", size, &text(first(data)), || first(black_box(data)));
        answered!("bin2hex", size, |v| v.into_bytes(), hex::encode(black_box(data)));
        answered!("strtolower", size, |v| v, black_box(data).to_ascii_lowercase());
        answered!("str_replace", size, |v| v.into_bytes(), black_box(string).replace('o', "00"));
        answered!("strtr", size, |v| v, {
            black_box(data)
                .iter()
                .map(|&byte| match byte {
                    b'l' => b'0',
                    b'o' => b'1',
                    other => other,
                })
                .collect::<Vec<u8>>()
        });
        answered!("addcslashes", size, |v| v, addcslashes(black_box(data)));
        answered!("crc32", size, |v| text(v), crc32fast::hash(black_box(data)));
        answered!("rawurlencode", size, |v| v.into_bytes(), percent_encode(black_box(data), RAW).to_string());
        answered!("rawurldecode", size, |v| v, percent_decode(black_box(raw.as_bytes())).collect::<Vec<u8>>());
        answered!(
            "preg_match_all",
            size,
            |v| joined(&v.iter().map(|set| set.get(1).expect("the group matched").as_bytes()).collect::<Vec<_>>()),
            every_word
                .captures_iter(black_box(data))
                .map(|set| set.expect("the pattern matches without an error"))
                .collect::<Vec<_>>()
        );
        let words: Vec<&[u8]> = data.split(|&byte| byte == b' ').collect();
        answered!(
            "preg_grep",
            size,
            |v| joined(&v),
            black_box(&words)
                .iter()
                .copied()
                .filter(|word| last_bang.is_match(word).expect("the pattern matches without an error"))
                .collect::<Vec<_>>()
        );
        answered!("preg_split", size, |v| joined(&v), pcre2_split(compiled[black_box(r"/,\s*/")], black_box(data)));
        answered!(
            "preg_split~regex",
            size,
            |v| joined(&v),
            compiled_regex[black_box(r"/,\s*/")].split(black_box(data)).collect::<Vec<_>>()
        );
        answered!("preg_replace", size, |v| v, pcre2_replace(&o, b"0", black_box(data)));
        answered!("preg_replace~regex", size, |v| v.into_owned(), o_regex.replace_all(black_box(data), &b"0"[..]));
        answered!(
            "preg_match",
            size,
            |v| flag(v.is_some()).to_vec(),
            word.captures(black_box(data)).expect("the pattern matches without an error")
        );
        answered!(
            "preg_test",
            size,
            |v| flag(v).to_vec(),
            compiled[black_box(r"/(w\w+)!/")].is_match(black_box(data)).expect("the pattern matches without an error")
        );
        answered!(
            "preg_test~regex",
            size,
            |v| flag(v).to_vec(),
            compiled_regex[black_box(r"/(w\w+)!/")].is_match(black_box(data))
        );
        answered!("preg_match~regex", size, |v| flag(v.is_some()).to_vec(), word_regex.captures(black_box(data)));
    }

    for (size, data, needle) in [("short", SHORT, &b"world"[..]), ("long", long.as_slice(), &b"END"[..])] {
        answered!("strpos", size, |v| text(v.unwrap()), memchr::memmem::find(black_box(data), needle));
        answered!("str_contains", size, |v| flag(v).to_vec(), memchr::memmem::find(black_box(data), needle).is_some());
        answered!(
            "strpbrk",
            size,
            |v| v.unwrap().to_vec(),
            memchr::memchr(needle[0], black_box(data)).map(|at| &data[at..])
        );
    }
    for (size, data, needle) in
        [("short", SHORT, &b"o"[..]), ("long", long.as_slice(), &b"Hello, PHP# world!Hello"[..])]
    {
        answered!("strrpos", size, |v| text(v.unwrap()), memchr::memmem::rfind(black_box(data), needle));
    }
    for (size, data) in [("short", &b"  Hello, PHP# world!  "[..]), ("long", spaced.as_slice())] {
        answered!("trim", size, |v| v.to_vec(), trim(black_box(data)));
        answered!("rtrim", size, |v| v.to_vec(), rtrim(black_box(data)));
    }
    for (size, data) in [("short", SHORT), ("long", long.as_slice())] {
        let string = std::str::from_utf8(data).expect("the input is ASCII");
        answered!("ltrim", size, |v| v.to_vec(), black_box(data).trim_ascii_start());
        answered!("str_repeat", size, |v| v, black_box(data).repeat(4));
        let (padded, length) = if size == "short" { (&b"7"[..], 9) } else { (data, data.len() + 4096) };
        answered!("str_pad", size, |v| v, {
            let mut text = black_box(padded).to_vec();
            text.resize(black_box(length), b'0');
            text
        });
        answered!("strcasecmp", size, |v| text(v as i8), {
            let lowered = |data: &[u8]| black_box(data).to_ascii_lowercase();
            lowered(data).cmp(&lowered(data))
        });
        answered!("strncmp", size, |v| text(v as i8), black_box(data).cmp(black_box(data)));
        answered!(
            "strspn",
            size,
            |v| text(v),
            black_box(data).iter().take_while(|byte| b"Hello, PHP# wrd!".contains(byte)).count()
        );
        answered!("strcspn", size, |v| text(v), memchr::memchr2(b'\n', b'\r', black_box(data)).unwrap_or(data.len()));
        answered!(
            "stripos",
            size,
            |v| text(v.unwrap()),
            memchr::memmem::find(&black_box(data).to_ascii_lowercase(), b"world")
        );
        answered!(
            "strstr",
            size,
            |v| v.unwrap().to_vec(),
            memchr::memmem::find(black_box(data), b"world").map(|at| &data[at..])
        );
        answered!("strtoupper", size, |v| v, black_box(data).to_ascii_uppercase());
        answered!("substr_count", size, |v| text(v), memchr::memmem::find_iter(black_box(data), b"lo").count());
        answered!("substr_replace", size, |v| v.into_bytes(), {
            let mut replaced = black_box(string).to_owned();
            replaced.replace_range(0..1, "J");
            replaced
        });
        case("str_split", size, None, || black_box(data).chunks(3).map(<[u8]>::to_vec).collect::<Vec<_>>());
        answered!("addslashes", size, |v| v.into_bytes(), {
            let mut slashed = String::with_capacity(string.len());
            for letter in black_box(string).chars() {
                if matches!(letter, '\'' | '"' | '\\') {
                    slashed.push('\\');
                }
                slashed.push(letter);
            }
            slashed
        });
        answered!("stripslashes", size, |v| v.into_bytes(), black_box(string).replace('\\', ""));
        answered!("quotemeta", size, |v| v.into_bytes(), {
            let mut quoted = String::with_capacity(string.len());
            for letter in black_box(string).chars() {
                if ".\\+*?[^]$()".contains(letter) {
                    quoted.push('\\');
                }
                quoted.push(letter);
            }
            quoted
        });
        answered!("str_rot13", size, |v| v, {
            let turned = |byte: &u8| match byte {
                b'a'..=b'm' | b'A'..=b'M' => byte + 13,
                b'n'..=b'z' | b'N'..=b'Z' => byte - 13,
                _ => *byte,
            };
            black_box(data).iter().map(turned).collect::<Vec<_>>()
        });
        answered!("nl2br", size, |v| v.into_bytes(), black_box(string).replace('\n', "<br />\n"));
        answered!("substr_compare", size, |v| text(v), i64::from(black_box(data)[..5].cmp(b"Hello") as i8));
        case("hex2bin", size, None, || hex::decode(black_box(hex::encode(data))));
        answered!("stristr", size, |v| v.unwrap().to_vec(), {
            let at = black_box(data).to_ascii_lowercase().windows(5).position(|window| window == b"world");
            at.map(|at| &data[at..])
        });
        case("soundex", size, None, || {
            let mut code = *b"0000";
            let (mut written, mut last) = (0, b'0');
            for letter in black_box(data).iter().filter(|byte| byte.is_ascii_alphabetic()).map(u8::to_ascii_uppercase) {
                let sound = b"01230120022455012623010202"[usize::from(letter - b'A')];
                if written == 0 {
                    code[0] = letter;
                    written = 1;
                } else if sound != b'0' && sound != last {
                    code[written] = sound;
                    written += 1;
                }
                last = sound;
                if written == code.len() {
                    break;
                }
            }
            code
        });
        let settings =
            format!("[section]\nname = \"{string}\"\nflags[] = on\n").repeat(if size == "short" { 1 } else { 20 });
        case("parse_ini_string", size, None, || sections(black_box(&settings)));
        let file = std::env::temp_dir().join(format!("theirs-{size}.ini"));
        std::fs::write(&file, &settings).unwrap_or_default();
        case("parse_ini_file", size, None, || sections(&std::fs::read_to_string(black_box(&file)).unwrap_or_default()));
        case("pathinfo", size, None, || {
            let path = std::path::Path::new(black_box(string));
            (path.parent(), path.file_name(), path.extension(), path.file_stem())
        });
        case("readfile", size, None, || std::fs::read(black_box(&file)));
        case("glob", size, None, || std::fs::exists(black_box(&file)));
        case("metaphone", size, None, || {
            black_box(string).chars().filter(|letter| !"aeiou".contains(*letter)).collect::<String>()
        });
        case("strtok", size, None, || black_box(string).split(' ').find(|token| !token.is_empty()));
        case("str_ireplace", size, None, || black_box(string).to_ascii_lowercase().replace("php", "Rust"));
        case("escapeshellcmd", size, None, || black_box(string).replace('\'', "\\'"));
        for name in ["filegroup", "stat"] {
            case(name, size, None, || std::fs::metadata(black_box(&file)));
        }
        for name in ["lstat", "linkinfo"] {
            case(name, size, None, || std::fs::symlink_metadata(black_box(&file)));
        }
        // The standard library asks no filesystem for its size.
        for name in ["disk_total_space", "disk_free_space", "diskfreespace"] {
            case(name, size, None, || std::fs::metadata(black_box("/tmp")));
        }
        for name in ["crypt", "password_hash_bcrypt"] {
            case(name, size, None, || black_box(string).bytes().map(u64::from).sum::<u64>());
        }
        for name in ["password_verify_bcrypt", "password_get_info", "password_needs_rehash"] {
            case(name, size, None, || black_box("$2y$04$").split('$').nth(2));
        }
        answered!("strnatcmp", size, |v| text(v), i64::from(black_box(data).cmp(black_box(data)) as i8));
        answered!("strnatcasecmp", size, |v| text(v), {
            let lowered = |held: &[u8]| held.to_ascii_lowercase();
            i64::from(lowered(black_box(data)).cmp(&lowered(black_box(data))) as i8)
        });
        answered!("quoted_printable_encode", size, |v| v, {
            let mut written = Vec::with_capacity(data.len());
            let mut line = 0;
            for &byte in black_box(data) {
                if line == 75 {
                    written.extend_from_slice(b"=\r\n");
                    line = 0;
                }
                written.push(byte);
                line += 1;
            }
            written
        });
        answered!("quoted_printable_decode", size, |v| v, {
            black_box(data).split(|&byte| byte == b'=').collect::<Vec<_>>().concat()
        });
        answered!("ucfirst", size, |v| v, {
            let mut raised = black_box(data).to_vec();
            raised[0].make_ascii_uppercase();
            raised
        });
        answered!("ucwords", size, |v| v, {
            let mut raised = black_box(data).to_vec();
            let mut starts = true;
            for byte in &mut raised {
                if starts {
                    byte.make_ascii_uppercase();
                }
                starts = byte.is_ascii_whitespace();
            }
            raised
        });
        answered!("preg_quote", size, |v| v, {
            let mut quoted = Vec::with_capacity(data.len());
            for &byte in black_box(data) {
                if b".\\+*?[^]$(){}=!><|:-#".contains(&byte) {
                    quoted.push(b'\\');
                }
                quoted.push(byte);
            }
            quoted
        });
    }
    for (size, path) in [("short", "/etc/hosts"), ("long", long_path.as_str())] {
        answered!("basename", size, |v| v.unwrap(), {
            Path::new(black_box(path)).file_name().map(|name| name.as_encoded_bytes().to_vec())
        });
        answered!("dirname", size, |v| v.unwrap(), {
            Path::new(black_box(path)).parent().map(|folder| folder.as_os_str().as_encoded_bytes().to_vec())
        });
    }
    for (size, one, two) in [("short", "8.5.1", "8.4.0"), ("long", "10.20.30.40-alpha1", "10.20.30.40-beta2")] {
        answered!("version_compare", size, |v| text(v as i8), {
            let parts = |version: &str| {
                version.split(['.', '-']).map(|part| (part.parse::<u64>().ok(), part.to_owned())).collect::<Vec<_>>()
            };
            parts(black_box(one)).cmp(&parts(black_box(two)))
        });
    }
    for (size, list) in [("short", &[b"a".as_slice(), b"b", b"c"][..]), ("long", pieces.as_slice())] {
        answered!("implode", size, |v| v, black_box(list).join(&b','));
    }
    for (size, data) in [("short", "a,b,c"), ("long", commas.as_str())] {
        answered!("explode", size, |v| joined(&v), black_box(data).split(',').collect::<Vec<_>>());
    }
    for (size, value) in [("short", 65i64), ("long", 1089)] {
        answered!("chr", size, |v| vec![v], black_box(value).rem_euclid(256) as u8);
    }
    for (size, one, two) in [("short", "1.50", "2.25"), ("long", first.as_str(), second.as_str())] {
        answered!("bccomp", size, |v| text(v as i8), bccomp(black_box(one), black_box(two)));
    }
    for (size, one, two) in [("short", "1.50", "2.25"), ("long", first.as_str(), second.as_str())] {
        let read = |number: &str| BigDecimal::from_str(black_box(number)).expect("the input is a number");
        case("numberNew", size, None, || read(one).to_plain_string());
        case("numberAdd", size, None, || (read(one) + read(two)).to_plain_string());
        case("numberSub", size, None, || (read(one) - read(two)).to_plain_string());
        case("numberMul", size, None, || (read(one) * read(two)).to_plain_string());
        case("numberDiv", size, None, || (read(one) / read(two)).with_scale(10).to_plain_string());
        case("numberMod", size, None, || (read(one) % read(two)).to_plain_string());
        case("numberPow", size, None, || (0..4).fold(read(one), |power, _| power * read(one)).to_plain_string());
        case("numberRound", size, None, || read(one).with_scale_round(0, Rounding::HalfEven).to_plain_string());
    }
    let start = Instant::now();
    for size in ["short", "long"] {
        case("time", size, None, || SystemTime::now().duration_since(UNIX_EPOCH).map(|since| since.as_secs()));
        case("hrtime", size, None, || start.elapsed().as_nanos());
        case("getcwd", size, None, std::env::current_dir);
    }
    for (size, path) in [("short", "/etc/hosts"), ("long", long_path.as_str())] {
        answered!("is_file", size, |v| flag(v).to_vec(), Path::new(black_box(path)).is_file());
    }
    for (size, value) in [("short", &b"yes"[..]), ("long", long.as_slice())] {
        answered!("filter_bool", size, |v| v.map_or(&b"null"[..], flag).to_vec(), boolean(black_box(value)));
    }
    for (size, value) in [("short", "192.168.1.1"), ("long", "2001:0db8:85a3:0000:0000:8a2e:0370:7334")] {
        answered!("filter_ip", size, |v| flag(v).to_vec(), IpAddr::from_str(black_box(value)).is_ok());
        answered!(
            "inet_pton",
            size,
            |v| v,
            match IpAddr::from_str(black_box(value)).expect("the input is an address") {
                IpAddr::V4(address) => address.octets().to_vec(),
                IpAddr::V6(address) => address.octets().to_vec(),
            }
        );
    }
    for (size, value) in [("short", "example.com"), ("long", long_host.as_str())] {
        answered!("filter_domain", size, |v| flag(v).to_vec(), hostname(black_box(value)));
    }
    for (size, value) in [("short", "a@example.com"), ("long", long_email.as_str())] {
        answered!("filter_email", size, |v| flag(v).to_vec(), EmailAddress::is_valid(black_box(value)));
    }
    for (size, value) in [("short", "http://example.com/p?q=1#f"), ("long", long_url.as_str())] {
        answered!("filter_url", size, |v| flag(v).to_vec(), Url::parse(black_box(value)).is_ok());
        answered!(
            "parse_url",
            size,
            |v| {
                let url = v.unwrap();
                joined(&[url.host_str(), Some(url.path()), url.query(), url.fragment()].map(Option::unwrap))
            },
            Url::parse(black_box(value))
        );
    }
    answered!("sprintf", "short", |v| v.into_bytes(), format!("{} items in {}", black_box(3i64), black_box("a cart")));
    answered!("sprintf", "long", |v| v.into_bytes(), {
        let mut out = String::new();
        for value in black_box(&arguments) {
            write!(out, "{value},").expect("a String takes every write");
        }
        out
    });
    for (size, value) in [("short", 0.5f64), ("long", 0.123_456_789)] {
        case("sqrt", size, None, || black_box(value).sqrt());
        case("atan2", size, None, || black_box(value).atan2(black_box(3.5)));
        case("ceil", size, None, || black_box(value).ceil());
        answered!("is_nan", size, |v| flag(v).to_vec(), black_box(value).is_nan());
        case("sin", size, None, || black_box(value).sin());
        for (name, function) in [
            ("acos", f64::acos as fn(f64) -> f64),
            ("asin", f64::asin as fn(f64) -> f64),
            ("atan", f64::atan as fn(f64) -> f64),
            ("atanh", f64::atanh as fn(f64) -> f64),
            ("cos", f64::cos as fn(f64) -> f64),
            ("cosh", f64::cosh as fn(f64) -> f64),
            ("exp", f64::exp as fn(f64) -> f64),
            ("log10", f64::log10 as fn(f64) -> f64),
            ("sinh", f64::sinh as fn(f64) -> f64),
            ("tan", f64::tan as fn(f64) -> f64),
            ("tanh", f64::tanh as fn(f64) -> f64),
            ("asinh", f64::asinh as fn(f64) -> f64),
            ("expm1", f64::exp_m1 as fn(f64) -> f64),
            ("log1p", f64::ln_1p as fn(f64) -> f64),
            ("deg2rad", f64::to_radians as fn(f64) -> f64),
            ("rad2deg", f64::to_degrees as fn(f64) -> f64),
        ] {
            case(name, size, None, || function(black_box(value)));
        }
        case("acosh", size, None, || black_box(value + 1.0).acosh());
        case("fmod", size, None, || black_box(100.5) % black_box(value));
        case("fpow", size, None, || black_box(value).powf(black_box(3.5)));
        case("hypot", size, None, || black_box(value).hypot(black_box(3.5)));
        case("pi", size, None, || std::f64::consts::PI);
        case("log", size, None, || black_box(value).ln());
        let rounded = format!("{:.6}", round(value, 2));
        batch("round", size, rounded.as_bytes(), || round(black_box(value), black_box(2)));
        case("random_int", size, None, || {
            rand::Rng::random_range(&mut rand::rng(), black_box(1)..=black_box(1_000_000))
        });
    }
    for (size, value) in [("short", 255i64), ("long", i64::MAX)] {
        answered!("intdiv", size, |v| text(v), black_box(value).checked_div(7).unwrap_or_default());
        answered!("dechex", size, |v| v, format!("{:x}", black_box(value)).into_bytes());
        answered!("decbin", size, |v| v, format!("{:b}", black_box(value)).into_bytes());
        answered!("decoct", size, |v| v, format!("{:o}", black_box(value)).into_bytes());
    }
    for (size, times) in [("short", 1), ("long", 20)] {
        let text = "123 abc ".repeat(times);
        answered!("sscanf", size, |v| v, {
            let mut words = black_box(&text).split_ascii_whitespace();
            let mut read = Vec::with_capacity(2 * times);
            while let (Some(number), Some(word)) = (words.next(), words.next()) {
                read.push((number.parse::<i64>().unwrap_or_default(), word.to_owned()));
            }
            read.iter().map(|(number, word)| format!("{number},{word}")).collect::<Vec<_>>().join(",").into_bytes()
        });
    }
    for (size, value) in [("short", "ff"), ("long", "7fffffffffffff")] {
        answered!("hexdec", size, |v| text(v), i64::from_str_radix(black_box(value), 16).unwrap_or_default());
        answered!("base_convert", size, |v| v, {
            let mut left = u64::from_str_radix(black_box(value), 16).unwrap_or_default();
            let mut written = Vec::new();
            loop {
                written.push(std::char::from_digit((left % 36) as u32, 36).unwrap_or('0') as u8);
                left /= 36;
                if left == 0 {
                    break;
                }
            }
            written.reverse();
            written
        });
    }
    answered!("abs", "short", |v| text(v), black_box(-5i64).abs());
    answered!("abs", "long", |v| text(v), black_box(-5.5f64).abs());
    for (size, value) in [("short", 3.7f64), ("long", -1e15 + 0.5)] {
        answered!("floor", size, |v| format!("{v:.1}").into_bytes(), black_box(value).floor());
        answered!("is_finite", size, |v| flag(v).to_vec(), black_box(value).is_finite());
    }
    for (size, list) in [("short", &[3i64, 1, 2][..]), ("long", numbers.as_slice())] {
        answered!("max", size, |v| text(v.unwrap()), black_box(list).iter().max().copied());
        answered!("min", size, |v| text(v.unwrap()), black_box(list).iter().min().copied());
    }
    answered!("strval", "short", |v| v.into_bytes(), black_box(42i64).to_string());
    answered!("strval", "long", |v| v.into_bytes(), black_box(1.0f64 / 3.0).to_string());
    for (size, value) in [("short", "12.5"), ("long", digits.as_str())] {
        answered!("is_numeric", size, |v| flag(v).to_vec(), black_box(value).trim_start().parse::<f64>().is_ok());
    }
    for (size, value) in [("short", "42"), ("long", "   -123456789012345 apples and pears")] {
        answered!("intval", size, |v| text(v), intval(black_box(value)));
    }
    for (size, list) in [("short", &values[1..2]), ("long", values.as_slice())] {
        let packed: Vec<u8> = list.iter().flat_map(|value| value.to_be_bytes()).collect();
        // The twin takes PHP values too, reads its format and answers PHP's ints, so it does the work pack and unpack do.
        let format = if list.len() == 1 { "N" } else { "N100" };
        let held: Vec<Scalar> = list.iter().map(|&value| Scalar::Int(value.into())).collect();
        answered!("pack", size, |v| v, {
            let (code, count) = entry(black_box(format));
            assert_eq!(code, b'N', "the twin reads N and N100 only");
            black_box(held.as_slice())[..count]
                .iter()
                .flat_map(|value| match *value {
                    Scalar::Int(value) => (value as u32).to_be_bytes(),
                    _ => [0; 4],
                })
                .collect::<Vec<u8>>()
        });
        answered!("unpack", size, |v| joined(&v.iter().map(i64::to_string).collect::<Vec<_>>()), {
            let (code, count) = entry(black_box(format));
            assert_eq!(code, b'N', "the twin reads N and N100 only");
            black_box(packed.as_slice())[..4 * count]
                .chunks_exact(4)
                .map(|bytes| i64::from(u32::from_be_bytes(bytes.try_into().expect("a chunk holds four bytes"))))
                .collect::<Vec<i64>>()
        });
    }
    for (size, length) in [("short", 16), ("long", 4096)] {
        case("random_bytes", size, None, || {
            let mut bytes = vec![0; black_box(length)];
            getrandom::fill(&mut bytes).map(|()| bytes)
        });
    }
    // PHP's array is an ordered hash table, so the twin of each is the same work on `IndexMap`.
    for (size, count) in [("short", 1), ("long", 200)] {
        let text = "Héllo, PHP# wörld! 世界 ".repeat(count);
        let spaced = format!("  \t{text} \n ");
        case("mb_strlen", size, None, || black_box(&text).chars().count());
        case("mb_substr", size, None, || black_box(&text).chars().skip(7).take(8).collect::<String>());
        case("mb_strpos", size, None, || black_box(&text).find("世界").map(|at| text[..at].chars().count()));
        case("mb_stripos", size, None, || black_box(&text).to_lowercase().find(&"WÖRLD".to_lowercase()));
        case("mb_strrpos", size, None, || black_box(&text).rfind("PHP").map(|at| text[..at].chars().count()));
        case("mb_strstr", size, None, || black_box(&text).find("世").map(|at| text[at..].to_owned()));
        case("mb_substr_count", size, None, || black_box(&text).matches('l').count());
        case("mb_str_split", size, None, || black_box(&text).chars().map(String::from).collect::<Vec<_>>());
        case("mb_strtoupper", size, None, || black_box(&text).to_uppercase());
        case("mb_strtolower", size, None, || black_box(&text).to_lowercase());
        case("mb_trim", size, None, || black_box(&spaced).trim().to_owned());
        case("mb_ltrim", size, None, || black_box(&spaced).trim_start().to_owned());
        case("mb_rtrim", size, None, || black_box(&spaced).trim_end().to_owned());
        case("mb_ucfirst", size, None, || first_cased(black_box(&text), char::to_uppercase));
        case("mb_lcfirst", size, None, || first_cased(black_box(&text), char::to_lowercase));
        case("mb_convert_case", size, None, || title_cased(black_box(&text)));
        case("normalizer_normalize", size, None, || black_box(&text).nfc().collect::<String>());
        case("mb_str_pad", size, None, || {
            let mut padded = black_box(&text).clone();
            padded.extend(std::iter::repeat_n('·', (24 * count).saturating_sub(text.chars().count())));
            padded
        });
        case("mb_check_encoding", size, None, || std::str::from_utf8(black_box(text.as_bytes())).is_ok());
        case("mb_scrub", size, None, || String::from_utf8_lossy(black_box(text.as_bytes())).into_owned());
        case("mb_ord", size, None, || black_box("世").chars().next());
        case("mb_chr", size, None, || char::from_u32(black_box(0x4E16)).map(String::from));
        case("mb_convert_encoding", size, None, || {
            black_box(&text).encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()
        });
    }
    for (size, count) in [("short", 3i64), ("long", 1000)] {
        let array: IndexMap<i64, i64> = (0..count).map(|n| (n, n)).collect();
        let last = count - 1;
        let listed = |values: &mut dyn Iterator<Item = i64>| -> IndexMap<i64, i64> {
            values.enumerate().map(|(at, value)| (at as i64, value)).collect()
        };
        answered!("in_array", size, |v| flag(v).to_vec(), black_box(&array).values().any(|&value| value == last));
        answered!("array_search", size, |v| flag(v.is_some()).to_vec(), {
            black_box(&array).iter().find(|&(_, &value)| value == last).map(|(&key, _)| key)
        });
        answered!("array_keys", size, |v| text(v.len()), listed(&mut black_box(&array).keys().copied()));
        answered!("array_values", size, |v| text(v.len()), listed(&mut black_box(&array).values().copied()));
        answered!("array_merge", size, |v| text(v.len()), {
            listed(&mut black_box(&array).values().chain(array.values()).copied())
        });
        answered!("array_reverse", size, |v| text(v.len()), listed(&mut black_box(&array).values().rev().copied()));
        answered!("array_slice", size, |v| text(v.len()), listed(&mut black_box(&array).values().skip(1).copied()));
        answered!("array_flip", size, |v| text(v.len()), {
            black_box(&array).iter().map(|(&key, &value)| (value, key)).collect::<IndexMap<_, _>>()
        });
        answered!("array_fill_keys", size, |v| text(v.len()), {
            black_box(&array).values().map(|&key| (key, last)).collect::<IndexMap<_, _>>()
        });
        answered!("array_combine", size, |v| text(v.len()), {
            black_box(&array).values().copied().zip(array.values().copied()).collect::<IndexMap<_, _>>()
        });
        answered!("array_implode", size, |v| v.into_bytes(), {
            black_box(&array).values().map(i64::to_string).collect::<Vec<_>>().join(",")
        });
        let changed = |edit: &dyn Fn(&mut IndexMap<i64, i64>)| {
            let mut copy = array.clone();
            edit(&mut copy);
            copy.len()
        };
        answered!("array_pop", size, |v| text(v), changed(&|copy| _ = copy.pop()));
        answered!(
            "array_shift",
            size,
            |v| text(v),
            changed(&|copy| *copy = listed(&mut copy.values().skip(1).copied()))
        );
        answered!("array_unshift", size, |v| text(v), {
            changed(&|copy| *copy = listed(&mut std::iter::once(last).chain(copy.values().copied())))
        });
        answered!("array_splice", size, |v| text(v), {
            changed(&|copy| {
                let kept = copy.values().take(1).chain(array.values()).chain(copy.values().skip(2));
                *copy = listed(&mut kept.copied());
            })
        });
        let kept = |wanted: &dyn Fn(i64, i64) -> bool| -> IndexMap<i64, i64> {
            black_box(&array).iter().filter(|&(&key, &value)| wanted(key, value)).map(|(&k, &v)| (k, v)).collect()
        };
        answered!("array_diff", size, |v| text(v.len()), {
            let unwanted: HashSet<String> = array.values().map(i64::to_string).collect();
            kept(&|_, value| !unwanted.contains(&value.to_string()))
        });
        answered!("array_diff_key", size, |v| text(v.len()), kept(&|key, _| !array.contains_key(&key)));
        answered!("array_unique", size, |v| text(v.len()), {
            let mut seen = HashSet::new();
            let first = |(_, value): &(&i64, &i64)| seen.insert(value.to_string());
            black_box(&array).iter().filter(first).map(|(&k, &v)| (k, v)).collect::<IndexMap<_, _>>()
        });
        answered!("array_pad", size, |v| text(v.len()), {
            listed(&mut black_box(&array).values().copied().chain([last, last]))
        });
        let replaced = || {
            let mut copy = black_box(&array).clone();
            copy.extend(array.iter().map(|(&key, &value)| (key, value)));
            copy
        };
        answered!("array_replace", size, |v| text(v.len()), replaced());
        answered!("array_replace_recursive", size, |v| text(v.len()), replaced());
        answered!("array_merge_recursive", size, |v| text(v.len()), {
            listed(&mut black_box(&array).values().copied())
        });
        answered!("array_is_list", size, |v| flag(v).to_vec(), {
            black_box(&array).keys().zip(0..).all(|(&key, at)| key == at)
        });
        answered!("array_count_values", size, |v| text(v.len()), {
            let mut counts = IndexMap::new();
            black_box(&array).values().for_each(|&value| *counts.entry(value).or_insert(0i64) += 1);
            counts
        });
        answered!(
            "array_fill",
            size,
            |v| text(v.len()),
            listed(&mut std::iter::repeat_n(last, black_box(count) as usize))
        );
        answered!("array_chunk", size, |v| text(v.len()), {
            let values: Vec<i64> = black_box(&array).values().copied().collect();
            values.chunks(10).map(|chunk| listed(&mut chunk.iter().copied())).collect::<Vec<_>>()
        });
        answered!("array_map", size, |v| text(v.len()), {
            black_box(&array).iter().map(|(&key, &value)| (key, black_box(value))).collect::<IndexMap<_, _>>()
        });
        answered!("array_filter", size, |v| text(v.len()), kept(&|_, value| value != 0));
        answered!("array_reduce", size, |v| text(usize::from(v != 0)), {
            black_box(&array).values().fold(0, |_, &value| black_box(value))
        });
        answered!("array_find", size, |v| flag(v.is_some()).to_vec(), {
            black_box(&array).iter().find(|&(_, &value)| black_box(value == last)).map(|(&key, _)| key)
        });
    }
    let words: Vec<String> = (0..1000).map(|n| format!("key{n}")).collect();
    let ints: IndexMap<i64, i64> = (0..1000).map(|n| (n * 7, n)).collect();
    let strings: IndexMap<&str, i64> = words.iter().zip(0..).map(|(word, n)| (word.as_str(), n)).collect();
    case("table_build", "int", None, || (0..1000).map(|n| (black_box(n) * 7, n)).collect::<IndexMap<i64, i64>>());
    case("table_read", "int", None, || (0..1000).filter_map(|n| ints.get(&(black_box(n) * 7))).count());
    case("table_isset", "int", None, || (0..1000).filter(|&n| ints.contains_key(&(black_box(n) * 7))).count());
    // A `foreach` copies each key and value into variables, so the judged twin does too. The one that reads each entry
    // where it lies is printed beside it.
    case("table_foreach", "int", None, || {
        ints.iter().for_each(|(&key, &value)| {
            black_box(key);
            black_box(value);
        });
    });
    case("table_foreach~read", "int", None, || ints.iter().for_each(|entry| _ = black_box(entry)));
    case("table_build", "string", None, || {
        words.iter().zip(0..).map(|(word, n)| (black_box(word.as_str()), n)).collect::<IndexMap<&str, i64>>()
    });
    case("table_read", "string", None, || {
        words.iter().filter_map(|word| strings.get(black_box(word.as_str()))).count()
    });
    case("table_isset", "string", None, || {
        words.iter().filter(|word| strings.contains_key(black_box(word.as_str()))).count()
    });
    // A `string` key is held again, as PHP holds it, not copied.
    let shared: IndexMap<Rc<str>, i64> = strings.iter().map(|(&word, &value)| (Rc::from(word), value)).collect();
    case("table_foreach", "string", None, || {
        shared.iter().for_each(|(key, &value)| {
            black_box(Rc::clone(key));
            black_box(value);
        });
    });
    case("table_foreach~read", "string", None, || strings.iter().for_each(|entry| _ = black_box(entry)));
    for (size, count) in [("short", 3i64), ("long", 1000)] {
        let ints: Vec<i64> = (0..count).map(|n| (n * 7919) % 10_007).collect();
        let strings: Vec<String> = ints.iter().map(|n| format!("key{n}")).collect();
        case("sort_ints", size, None, || {
            let mut copy = black_box(&ints).clone();
            copy.sort();
            copy
        });
        case("sort_strings", size, None, || {
            let mut copy: Vec<&str> = black_box(&strings).iter().map(String::as_str).collect();
            copy.sort();
            copy
        });
        case("ksort", size, None, || black_box(&ints).iter().copied().enumerate().collect::<IndexMap<_, _>>());
        // Each sorts both arrays by the caller's comparison. Those by value then walk them side by side.
        let named: Vec<(String, usize)> = (0..ints.len()).map(|n| (format!("Key{n}"), n)).collect();
        case("array_change_key_case", size, None, || {
            black_box(&named).iter().map(|(key, value)| (key.to_ascii_lowercase(), *value)).collect::<IndexMap<_, _>>()
        });
        case("array_rand", size, None, || {
            rand::seq::index::sample(&mut rand::rng(), black_box(&ints).len(), 2).into_vec()
        });
        for (name, shared) in [("array_udiff", false), ("array_uintersect", true)] {
            case(name, size, None, || walked(black_box(&ints), black_box(&ints), shared));
        }
        // Those by key look for each key from the start of the other array, as PHP's walk does.
        for (name, shared) in [
            ("array_diff_ukey", false),
            ("array_diff_uassoc", false),
            ("array_udiff_uassoc", false),
            ("array_intersect_ukey", true),
            ("array_intersect_uassoc", true),
            ("array_uintersect_uassoc", true),
        ] {
            case(name, size, None, || searched(black_box(&ints), black_box(&ints), shared));
        }
        for (name, shared) in [("array_udiff_assoc", false), ("array_uintersect_assoc", true)] {
            case(name, size, None, || {
                let other = black_box(&ints);
                let kept = black_box(&ints).iter().zip(0usize..).filter(|&(value, at)| {
                    other.get(at).is_some_and(|held| black_box(value.cmp(held)).is_eq()) == shared
                });
                kept.map(|(value, at)| (at, *value)).collect::<IndexMap<_, _>>()
            });
        }
        case("usort", size, None, || {
            let mut copy = black_box(&ints).clone();
            copy.sort_by(|one, two| black_box(one.cmp(two)));
            copy
        });
    }
    stored();
}

fn walked<T>(one: &[T], two: &[T], shared: bool) -> Vec<T>
where
    T: Ord + Copy,
{
    let sorted = |held: &[T]| {
        let mut sorted = held.to_vec();
        sorted.sort_by(|one, two| black_box(one.cmp(two)));
        sorted
    };
    let (first, second) = (sorted(one), sorted(two));
    let mut at = 0;
    first
        .into_iter()
        .filter(|value| {
            while second.get(at).is_some_and(|other| black_box(other.cmp(value)).is_lt()) {
                at += 1;
            }
            second.get(at).is_some_and(|other| black_box(other.cmp(value)).is_eq()) == shared
        })
        .collect()
}

fn searched<T>(one: &[T], two: &[T], shared: bool) -> Vec<T>
where
    T: Copy,
{
    let found = |key: usize| (0..two.len()).any(|other| black_box(other.cmp(&key)).is_eq());

    one.iter().copied().zip(0..).filter(|&(_, key)| found(key) == shared).map(|(value, _)| value).collect()
}

/// The sections of an INI text, each its names and values.
fn sections(text: &str) -> IndexMap<String, IndexMap<String, String>> {
    let mut read: IndexMap<String, IndexMap<String, String>> = IndexMap::new();
    let mut section = String::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            name.clone_into(&mut section);
        } else if let Some((name, value)) = line.split_once('=') {
            let held = read.entry(section.clone()).or_default();
            held.insert(name.trim().to_owned(), value.trim().trim_matches('"').to_owned());
        }
    }

    read
}

fn stored() {
    for (size, count) in [("short", 8i64), ("long", 1000)] {
        let numbers: Vec<i64> = (0..count).collect();
        let words: Vec<String> = (0..count).map(|at| format!("it's {at}")).collect();
        let text = b"abcdefgh".repeat(count as usize);
        case("array_sum", size, None, || black_box(&numbers).iter().try_fold(0i64, |sum, one| sum.checked_add(*one)));
        case("array_product", size, None, || {
            black_box(&numbers).iter().try_fold(1i64, |product, one| product.checked_mul(*one))
        });
        case("md5", size, None, || {
            let digest = <md5::Md5 as md5::Digest>::digest(black_box(&text));
            digest.iter().fold(String::with_capacity(32), |mut hex, byte| {
                write!(hex, "{byte:02x}").unwrap();
                hex
            })
        });
        case("serialize", size, None, || {
            let words = black_box(&words);
            let mut number = itoa::Buffer::new();
            let mut written = Vec::with_capacity(128);
            written.extend_from_slice(b"a:");
            written.extend_from_slice(number.format(words.len()).as_bytes());
            written.extend_from_slice(b":{");
            for (at, word) in words.iter().enumerate() {
                written.extend_from_slice(b"i:");
                written.extend_from_slice(number.format(at).as_bytes());
                written.extend_from_slice(b";s:");
                written.extend_from_slice(number.format(word.len()).as_bytes());
                written.extend_from_slice(b":\"");
                written.extend_from_slice(word.as_bytes());
                written.extend_from_slice(b"\";");
            }
            written.push(b'}');
            written
        });
        case("var_export", size, None, || {
            let mut written = String::from("array (\n");
            for (at, word) in black_box(&words).iter().enumerate() {
                writeln!(written, "  {at} => '{}',", word.replace('\'', "\\'")).unwrap();
            }
            written.push(')');
            written
        });
    }
}
