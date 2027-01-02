//! Times each of PHP's functions as sharp-runtime answers it.

// A benchmark stops at the first input that fails.
#![allow(clippy::expect_used, clippy::unwrap_used)]
// Its inputs are literal arithmetic.
#![allow(clippy::float_arithmetic, clippy::modulo_arithmetic)]

use std::borrow::Cow;
use std::ffi::OsStr;
use std::hint::black_box;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStrExt;

use sharp_runtime::Scalar;
use sharp_runtime::array;
use sharp_runtime::base64;
use sharp_runtime::bcmath;
use sharp_runtime::child;
use sharp_runtime::clock;
use sharp_runtime::compiled;
use sharp_runtime::csv;
use sharp_runtime::date;
use sharp_runtime::file;
use sharp_runtime::filter;
use sharp_runtime::format;
use sharp_runtime::functions;
use sharp_runtime::hash;
use sharp_runtime::html;
use sharp_runtime::iconv;
use sharp_runtime::ini_file;
use sharp_runtime::json;
use sharp_runtime::library;
use sharp_runtime::math;
use sharp_runtime::math::RoundingMode;
use sharp_runtime::mbstring as mb;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::key_of;
use sharp_runtime::names;
use sharp_runtime::network;
use sharp_runtime::normalizer;
use sharp_runtime::number;
use sharp_runtime::pack;
use sharp_runtime::password;
use sharp_runtime::pcre;
use sharp_runtime::process;
use sharp_runtime::random;
use sharp_runtime::scan;
use sharp_runtime::secret;
use sharp_runtime::sort;
use sharp_runtime::stream;
use sharp_runtime::string;
use sharp_runtime::url;
use sharp_runtime::value;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;
use sharp_runtime::version;
use sharp_runtime::zlib;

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

fn text(value: i64) -> Vec<u8> {
    value.to_string().into_bytes()
}

/// The functions of a file, on one of 18 bytes and one of 4 kB.
fn file_cases() {
    for (size, data) in [("short", SHORT.to_vec()), ("long", measure::long())] {
        let path = format!("/tmp/sharp-runtime-bench-{size}-{}", measure::part().0).into_bytes();
        let other = [path.as_slice(), b".copy"].concat();
        answered!("file_put_contents", size, |v| text(v.unwrap()), file::file_put_contents(&path, black_box(&data), 0));
        answered!("file_get_contents", size, |v| v.unwrap(), file::file_get_contents(black_box(&path)));
        answered!("file_exists", size, |v| flag(v).to_vec(), file::file_exists(black_box(&path)));
        answered!("is_readable", size, |v| flag(v).to_vec(), file::is_readable(black_box(&path)));
        answered!("is_writable", size, |v| flag(v).to_vec(), file::is_writable(black_box(&path)));
        answered!("realpath", size, |v| v.unwrap(), file::realpath(black_box(&path)));
        answered!("copy", size, |v| flag(v).to_vec(), file::copy(black_box(&path), &other));
        answered!(
            "file",
            size,
            |v| text(v.len() as i64),
            file::file(black_box(&path), 0, &mut |_| {}).unwrap().unwrap()
        );
        answered!("filemtime", size, |v| text(v), file::filemtime(black_box(&path), &mut |_| {}).unwrap());
        answered!("fileperms", size, |v| text(v), file::fileperms(black_box(&path), &mut |_| {}).unwrap());
        answered!("is_link", size, |v| flag(v).to_vec(), file::is_link(black_box(&path)));
        let folder = [path.as_slice(), b".d"].concat();
        case("mkdir_rmdir", size, None, || {
            let made = file::mkdir(&folder, 0o777, false, &mut |_| {});
            assert!(made && file::rmdir(&folder, &mut |_| {}), "the folder is made and removed");
        });
        case("tempnam", size, None, || {
            file::tempnam(b"/tmp", b"sharp").map(|made| std::fs::remove_file(OsStr::from_bytes(&made)))
        });
        for made in [path, other] {
            drop(std::fs::remove_file(OsStr::from_bytes(&made)));
        }
    }
}

/// A record, and a list of 100, as JSON.
fn documents() -> [(&'static str, String); 2] {
    let record = r#"{"name":"Hello, PHP# world!","id":42,"tags":["a","b"],"ratio":0.5,"ok":true}"#;

    [("short", record.to_owned()), ("long", format!("[{}]", vec![record; 100].join(",")))]
}

fn json_cases() {
    for (size, text) in &documents() {
        let Ok(value) = json::json_decode(text.as_bytes(), json::DEPTH) else {
            continue;
        };
        answered!("json_encode", size, |v| v.unwrap(), json::json_encode(black_box(&value), 0, json::DEPTH));
        let again = json::json_encode(&value, 0, json::DEPTH).unwrap_or_default();
        case("json_decode", size, Some(&again), || json::json_decode(black_box(text.as_bytes()), json::DEPTH));
        answered!("json_validate", size, |v| flag(v).to_vec(), json::json_validate(black_box(text.as_bytes()), 512));
        answered!(
            "storedValue",
            size,
            |v| json::json_encode(&v.unwrap(), 0, json::DEPTH).unwrap_or_default(),
            json::json_stored(black_box(&value))
        );
    }
}

/// An HTTP cookie's date, and that date in 20 other formats.
fn date_cases() {
    let long = "D, d M Y H:i:s|".repeat(20);
    for (size, format) in [("short", r"D, d M Y H:i:s \G\M\T"), ("long", long.as_str())] {
        answered!("gmdate", size, |v| v, date::gmdate(black_box(format.as_bytes()), black_box(1_798_113_600)));
    }
}

/// What `Sharp.Time.TimeZone` asks of a zone, one of the shortest name and one of a long one, and every name.
fn zone_cases() {
    for (size, zone) in [("short", &b"UTC"[..]), ("long", &b"America/Argentina/Buenos_Aires"[..])] {
        let name = Text::of(zone);
        answered!(
            "timezone_offset_get",
            size,
            |v| text(v.unwrap().offset),
            date::zone_of(black_box(&name), black_box(1_798_113_600))
        );
        answered!(
            "timezone_transitions_get",
            size,
            |v| flag(v.unwrap().changes).to_vec(),
            date::zone_of(black_box(&name), black_box(1_798_113_600))
        );
    }
    let names = || date::timezone_identifiers_list(black_box(false));
    answered!(
        "timezone_identifiers_list",
        "short",
        |v| joined(&v.iter().map(|name| name.as_bytes().to_vec()).collect::<Vec<_>>()),
        names()
    );
}

/// The same folder by a short and a long name, a variable of one byte and of 100, and the host's name.
fn process_cases() {
    let folder = format!("/tmp{}", "/../tmp".repeat(30));
    for (size, folder, value) in [("short", "/tmp".to_owned(), "a".to_owned()), ("long", folder, "a".repeat(100))] {
        answered!("chdir", size, |v| flag(v).to_vec(), file::chdir(black_box(folder.as_bytes())));
        let assignment = format!("BENCH_SET={value}");
        answered!(
            "putenv",
            size,
            |v| flag(v.unwrap_or_default()).to_vec(),
            process::putenv(black_box(assignment.as_bytes()))
        );
    }
    case("gethostname", "short", None, process::gethostname);
}

/// A short and a long record and path.
fn text_cases() {
    let record = "name,\"Hello, PHP#\",42".to_owned();
    let path = format!("/srv/{}app/report.tar.gz", "folder/".repeat(100));
    for (size, record, path) in [
        ("short", record.clone(), "/srv/app/report.tar.gz".to_owned()),
        ("long", [record.as_str(); 100].join(","), path),
    ] {
        answered!(
            "str_getcsv",
            size,
            |v| joined(&v.into_iter().flatten().collect::<Vec<_>>()),
            csv::str_getcsv(black_box(record.as_bytes()), b',', b'"', None)
        );
        answered!("pathinfo", size, |v| v.to_vec(), file::pathinfo_extension(black_box(path.as_bytes())));
        answered!("is_dir", size, |v| flag(v).to_vec(), file::is_dir(black_box(path.as_bytes())));
    }
}

/// A temporary file of one line and of 100, written and read back by line, and a program run to its end.
fn stream_cases() {
    for (size, lines) in [("short", 1), ("long", 100)] {
        let text = b"Hello, PHP# world!\n".repeat(lines);
        case("fgets", size, Some(&text), || {
            let Some(mut file) = stream::tmpfile() else {
                return 0;
            };
            file.fwrite(black_box(&text));
            file.rewind();

            std::iter::from_fn(|| file.fgets()).map(|line| line.len()).sum::<usize>()
        });
    }
    case("proc_open", "short", None, || {
        let program = child::Program::Listed(vec![b"true".to_vec()]);
        let descriptors =
            vec![(0, child::Descriptor::Pipe { read: true }), (1, child::Descriptor::Pipe { read: false })];
        child::proc_open(black_box(&program), descriptors, &child::Setting::default(), &mut |_| {})
            .map(|opened| opened.process.proc_close())
    });
}

const KEY: &[u8; 32] = b"kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk";
const NONCE: &[u8; 24] = b"nnnnnnnnnnnnnnnnnnnnnnnn";
const FIELD: &[u8] = b"App.User.token";

fn main() {
    stream_cases();
    file_cases();
    text_cases();
    date_cases();
    zone_cases();
    process_cases();
    json_cases();
    let long = measure::long();
    let spaced = [&[b' '; 512][..], &long, &[b' '; 512][..]].concat();
    let commas = b"abcdefgh,".repeat(1000);
    let digits = "1234567890".repeat(10);
    let (first, second) = (format!("{digits}.50"), format!("{digits}.25"));
    let long_path = format!("/tmp/{}", "a".repeat(200));
    let label = "a".repeat(60);
    let domain = "b".repeat(60);
    let long_host = format!("{label}.{label}.{label}.{label}.com");
    let long_email = format!("{label}@{domain}.{domain}.com");
    let long_url = format!("http://user:pw@example.com:8080/{}?q={}#f", "path/".repeat(100), "v".repeat(1500));
    let numbers: Vec<i64> = (0..10_000).map(|n| (n * 7919) % 10_007).collect();
    let format_long = "%d,".repeat(50);
    let arguments_long: Vec<Scalar> = (0..50).map(Scalar::Int).collect();
    let values: Vec<Scalar> = (0..100).map(Scalar::Int).collect();
    let pieces: Vec<&[u8]> = vec![b"abcdefgh"; 1000];
    let mut warn = |_: &str| {};

    for (size, data) in [("short", SHORT), ("long", long.as_slice())] {
        let encoded = base64::base64_encode(data);
        let raw = url::rawurlencode(data);
        let length = Some(data.len() as i64 - 8);
        let deflate = zlib::ENCODING_DEFLATE as i32;
        let packed = zlib::encode(data, -1, deflate).unwrap_or_default();
        answered!(
            "gzcompress",
            size,
            |v| zlib::decode(&v, deflate, 0).unwrap_or_default(),
            zlib::encode(black_box(data), -1, deflate).unwrap_or_default()
        );
        answered!("gzuncompress", size, |v| v, zlib::decode(black_box(&packed), deflate, 0).unwrap_or_default());
        answered!("base64_encode", size, |v| v, base64::base64_encode(black_box(data)));
        answered!("base64_decode", size, |v| v.unwrap(), base64::base64_decode(black_box(&encoded)));
        answered!("hash", size, |v| v.unwrap(), hash::hash(b"sha256", black_box(data)));
        answered!("hash_equals", size, |v| flag(v).to_vec(), hash::hash_equals(black_box(data), black_box(data)));
        let hashed = hash::password_hash(data);
        case("password_hash", size, None, || hash::password_hash(black_box(data)));
        answered!(
            "password_verify",
            size,
            |v| flag(v).to_vec(),
            hash::password_verify(black_box(data), hashed.as_bytes())
        );
        let sealed = secret::seal(KEY, NONCE, data, FIELD);
        answered!(
            "sodium_crypto_aead_xchacha20poly1305_ietf_encrypt",
            size,
            |v| v,
            secret::seal(KEY, NONCE, black_box(data), FIELD)
        );
        answered!(
            "sodium_crypto_aead_xchacha20poly1305_ietf_decrypt",
            size,
            |v| v.unwrap(),
            secret::open(KEY, NONCE, black_box(&sealed), FIELD)
        );
        answered!("strlen", size, |v| text(v), string::strlen(black_box(data)));
        answered!("substr", size, |v| v.to_vec(), string::substr(black_box(data), 7, length));
        answered!("str_starts_with", size, |v| flag(v).to_vec(), string::str_starts_with(black_box(data), b"Hello"));
        answered!("str_ends_with", size, |v| flag(v).to_vec(), string::str_ends_with(black_box(data), b"world!"));
        batch("ord", size, &text(string::ord(data)), || string::ord(black_box(data)));
        answered!("bin2hex", size, |v| v, string::bin2hex(black_box(data)));
        answered!("strtolower", size, |v| v, string::strtolower(black_box(data)));
        answered!("str_replace", size, |v| v, string::str_replace(&[b"o"], &[b"00"], black_box(data)));
        answered!("strtr", size, |v| v, string::strtr(black_box(data), b"lo", b"01"));
        answered!("addcslashes", size, |v| v, string::addcslashes(black_box(data), b"a..z", &mut |_| {}));
        answered!("crc32", size, |v| text(v), string::crc32(black_box(data)));
        answered!("rawurlencode", size, |v| v, url::rawurlencode(black_box(data)));
        answered!("rawurldecode", size, |v| v, url::rawurldecode(black_box(&raw)));
        answered!(
            "preg_split",
            size,
            |v| joined(&v.unwrap()),
            pcre::preg_split(br"/,\s*/", black_box(data), &mut |_| {})
        );
        answered!(
            "preg_replace",
            size,
            |v| v.unwrap().0.into_owned(),
            pcre::preg_replace(b"/o/", b"0", black_box(data), -1, &mut |_| {})
        );
        answered!(
            "preg_test",
            size,
            |v| flag(v.unwrap()).to_vec(),
            pcre::preg_test(br"/(w\w+)!/", black_box(data), &mut |_| {})
        );
        answered!(
            "preg_match_all",
            size,
            |v| joined(&v.unwrap().iter().map(|set| set.groups[1].value.unwrap()).collect::<Vec<_>>()),
            pcre::preg_match_all(br"/(\w+)!/", black_box(data), &mut |_| {}, |found| found)
        );
        let words: Vec<&[u8]> = data.split(|&byte| byte == b' ').collect();
        answered!(
            "preg_grep",
            size,
            |v| joined(&v.unwrap().0),
            pcre::preg_grep(br"/!\z/", black_box(&words), &mut |_| {})
        );
        let matched = pcre::preg_match(br"/(w\w+)!/", data, &mut warn).is_ok_and(|found| found.is_some());
        case("preg_match", size, Some(flag(matched)), || {
            pcre::preg_match(br"/(w\w+)!/", black_box(data), &mut |_| {}).is_ok_and(|found| found.is_some())
        });
    }

    for (size, data, needle) in [("short", SHORT, &b"world"[..]), ("long", long.as_slice(), &b"END"[..])] {
        answered!("strpos", size, |v| text(v.unwrap().unwrap()), string::strpos(black_box(data), needle, 0));
        answered!("str_contains", size, |v| flag(v).to_vec(), string::str_contains(black_box(data), needle));
        answered!("strpbrk", size, |v| v.unwrap().unwrap().to_vec(), string::strpbrk(black_box(data), &needle[..1]));
    }
    for (size, data, needle) in
        [("short", SHORT, &b"o"[..]), ("long", long.as_slice(), &b"Hello, PHP# world!Hello"[..])]
    {
        answered!("strrpos", size, |v| text(v.unwrap()), string::strrpos(black_box(data), needle, 0).unwrap());
    }
    for (size, data) in [("short", &b"  Hello, PHP# world!  "[..]), ("long", spaced.as_slice())] {
        answered!("trim", size, |v| v.to_vec(), string::trim(black_box(data), None, &mut |_| {}));
        answered!("rtrim", size, |v| v.to_vec(), string::rtrim(black_box(data), None, &mut |_| {}));
    }
    for (size, data) in [("short", SHORT), ("long", long.as_slice())] {
        answered!("ltrim", size, |v| v.to_vec(), string::ltrim(black_box(data), None, &mut |_| {}));
        answered!("str_repeat", size, |v| v.unwrap(), string::str_repeat(black_box(data), 4));
        let (padded, length) = if size == "short" { (&b"7"[..], 9) } else { (data, data.len() as i64 + 4096) };
        answered!("str_pad", size, |v| v.unwrap(), string::str_pad(black_box(padded), length, b"0", 1));
        answered!("strcasecmp", size, |v| text(v), string::strcasecmp(black_box(data), black_box(data)));
        answered!("strncmp", size, |v| text(v.unwrap()), string::strncmp(black_box(data), black_box(data), 1 << 20));
        answered!("strspn", size, |v| text(v), string::strspn(black_box(data), b"Hello, PHP# wrd!", 0, None));
        answered!("strcspn", size, |v| text(v), string::strcspn(black_box(data), b"\n\r", 0, None));
        answered!("stripos", size, |v| text(v.unwrap().unwrap()), string::stripos(black_box(data), b"WORLD", 0));
        answered!("strstr", size, |v| v.unwrap().to_vec(), string::strstr(black_box(data), b"world", false));
        answered!("strtoupper", size, |v| v, string::strtoupper(black_box(data)));
        answered!("substr_count", size, |v| text(v.unwrap()), string::substr_count(black_box(data), b"lo", 0, None));
        answered!("substr_replace", size, |v| v, string::substr_replace(black_box(data), b"J", 0, Some(1)));
        answered!("ucfirst", size, |v| v, string::ucfirst(black_box(data)));
        answered!("ucwords", size, |v| v, string::ucwords(black_box(data), None, &mut |_| {}));
        answered!("preg_quote", size, |v| v, pcre::preg_quote(black_box(data), None));
        case("str_split", size, None, || Array::list(string::str_split(black_box(data), 3).unwrap().map(Mixed::text)));
        answered!("addslashes", size, |v| v, string::addslashes(black_box(data)));
        answered!("stripslashes", size, |v| v, string::stripslashes(black_box(data)));
        answered!("quotemeta", size, |v| v, string::quotemeta(black_box(data)));
        answered!("str_rot13", size, |v| v, string::str_rot13(black_box(data)));
        answered!("nl2br", size, |v| v, string::nl2br(black_box(data), true));
        answered!("substr_compare", size, |v| text(v.unwrap()), {
            string::substr_compare(black_box(data), b"Hello", 0, Some(5), false)
        });
        case("hex2bin", size, None, || string::hex2bin(black_box(&string::bin2hex(data))));
        answered!("stristr", size, |v| v.unwrap().to_vec(), string::stristr(black_box(data), b"WORLD", false));
        answered!("soundex", size, |v| v.to_vec(), string::soundex(black_box(data)));
        let settings = settings(data, size);
        case("parse_ini_string", size, None, || {
            ini_file::parse(black_box(&settings), true, ini_file::Mode::Normal, b"Unknown", &mut |_| {})
        });
        let file = std::env::temp_dir().join(format!("ours-{size}.ini"));
        std::fs::write(&file, &settings).unwrap_or_default();
        case("parse_ini_file", size, None, || {
            let text = std::fs::read(black_box(&file)).unwrap_or_default();
            ini_file::parse(&text, true, ini_file::Mode::Normal, b"Unknown", &mut |_| {})
        });
        case("pathinfo", size, None, || string::pathinfo(black_box(data), string::PATHINFO_ALL));
        case("readfile", size, None, || std::fs::read(black_box(&file)));
        let named = file.as_os_str().as_encoded_bytes();
        case("glob", size, None, || sharp_runtime::file::glob(black_box(named), 0, &mut |_| {}));
        answered!("metaphone", size, |v| v, string::metaphone(black_box(data), 0));
        let held = sharp_runtime::value::Text::new(data.to_vec());
        answered!("strtok", size, |v| v.unwrap_or_default(), {
            string::strtok(Some(black_box(&held).clone()), b" ", &mut |_| {})
        });
        answered!(
            "str_ireplace",
            size,
            |v| v,
            string::str_ireplace_counting(&[b"PHP"], &[b"Rust"], black_box(data), &mut 0)
        );
        answered!("escapeshellcmd", size, |v| v, sharp_runtime::process::escapeshellcmd(black_box(data)));
        case("filegroup", size, None, || sharp_runtime::file::filegroup(black_box(named), &mut |_| {}));
        case("stat", size, None, || sharp_runtime::file::stat_entries(black_box(named), false, &mut |_| {}));
        case("lstat", size, None, || sharp_runtime::file::stat_entries(black_box(named), true, &mut |_| {}));
        case("linkinfo", size, None, || sharp_runtime::file::linkinfo(black_box(named), &mut |_| {}));
        for (name, free) in [("disk_total_space", false), ("disk_free_space", true), ("diskfreespace", true)] {
            case(name, size, None, || sharp_runtime::file::disk_space(black_box(b"/tmp"), free, &mut |_| {}));
        }
        let hash = password::bcrypt(b"secret", 4, &[7; 16]).unwrap_or_default();
        answered!("crypt", size, |v| v, password::crypt(black_box(data), b"rl"));
        case("password_hash_bcrypt", size, None, || password::bcrypt(black_box(data), 4, &[7; 16]).ok());
        case("password_verify_bcrypt", size, None, || password::verify(b"secret", black_box(&hash)));
        case("password_get_info", size, None, || password::bcrypt_cost(black_box(&hash)));
        case("password_needs_rehash", size, None, || password::bcrypt_cost(black_box(&hash)) != Some(12));
        answered!("strnatcmp", size, |v| text(v), string::natural_order(black_box(data), black_box(data), false));
        answered!("strnatcasecmp", size, |v| text(v), string::natural_order(black_box(data), black_box(data), true));
        answered!("quoted_printable_encode", size, |v| v, string::quoted_printable_encode(black_box(data)));
        answered!("quoted_printable_decode", size, |v| v, string::quoted_printable_decode(black_box(data)));
    }
    for (size, path) in [("short", "/etc/hosts"), ("long", long_path.as_str())] {
        answered!("basename", size, |v| v.to_vec(), string::basename(black_box(path.as_bytes()), b""));
        answered!("dirname", size, |v| v.to_vec(), string::dirname(black_box(path.as_bytes()), 1).unwrap());
    }
    for (size, one, two) in [("short", "8.5.1", "8.4.0"), ("long", "10.20.30.40-alpha1", "10.20.30.40-beta2")] {
        answered!(
            "version_compare",
            size,
            |v| text(v),
            version::version_compare(black_box(one.as_bytes()), two.as_bytes())
        );
    }
    for (size, list) in [("short", &[b"a".as_slice(), b"b", b"c"][..]), ("long", pieces.as_slice())] {
        answered!("implode", size, |v| v, string::implode(b",", black_box(list)));
    }
    for (size, data) in [("short", &b"a,b,c"[..]), ("long", commas.as_slice())] {
        answered!("explode", size, |v| joined(&v.unwrap()), string::explode(b",", black_box(data), i64::MAX));
    }
    for (size, value) in [("short", 65i64), ("long", 1089)] {
        answered!("chr", size, |v| vec![v], string::chr(black_box(value).rem_euclid(256), &mut |_| {}));
    }
    for (size, one, two) in [("short", "1.50", "2.25"), ("long", first.as_str(), second.as_str())] {
        answered!("bccomp", size, |v| text(v.unwrap()), bcmath::bccomp(black_box(one.as_bytes()), two.as_bytes(), 2));
    }
    // What a native program runs for each member of a `BcMath\Number`, with the scales the numbers give it.
    for (size, one, two) in [("short", "1.50", "2.25"), ("long", first.as_str(), second.as_str())] {
        let (first, second) = (one.as_bytes(), two.as_bytes());
        answered!("numberNew", size, |v| v.unwrap(), bcmath::number(black_box(first)));
        answered!("numberAdd", size, |v| v.unwrap(), bcmath::bcadd(black_box(first), second, 2));
        answered!("numberSub", size, |v| v.unwrap(), bcmath::bcsub(black_box(first), second, 2));
        answered!("numberMul", size, |v| v.unwrap(), bcmath::bcmul(black_box(first), second, 4));
        answered!("numberDiv", size, |v| v.unwrap(), bcmath::bcdiv(black_box(first), second, 10));
        answered!("numberMod", size, |v| v.unwrap(), bcmath::bcmod(black_box(first), second, 0));
        answered!("numberPow", size, |v| v.unwrap(), bcmath::bcpow(black_box(first), b"5", 10));
        let mode = RoundingMode::HalfEven;
        answered!("numberRound", size, |v| v.unwrap(), bcmath::bcround_by(black_box(first), 0, mode));
    }
    for size in ["short", "long"] {
        case("time", size, None, clock::time);
        case("hrtime", size, None, clock::hrtime);
        case("getcwd", size, None, file::getcwd);
    }
    for (size, path) in [("short", "/etc/hosts"), ("long", long_path.as_str())] {
        answered!("is_file", size, |v| flag(v).to_vec(), file::is_file(black_box(path.as_bytes())));
    }
    for (size, value) in [("short", &b"yes"[..]), ("long", long.as_slice())] {
        answered!("filter_bool", size, |v| v.map_or(&b"null"[..], flag).to_vec(), filter::boolean(black_box(value)));
    }
    for (size, value) in [("short", "192.168.1.1"), ("long", "2001:0db8:85a3:0000:0000:8a2e:0370:7334")] {
        answered!("filter_ip", size, |v| flag(v).to_vec(), filter::ip(black_box(value.as_bytes()), 0));
        answered!("inet_pton", size, |v| v.unwrap().unwrap(), network::inet_pton(black_box(value.as_bytes())));
    }
    for (size, value) in [("short", "example.com"), ("long", long_host.as_str())] {
        answered!("filter_domain", size, |v| flag(v).to_vec(), filter::hostname(black_box(value.as_bytes())));
    }
    for (size, value) in [("short", "a@example.com"), ("long", long_email.as_str())] {
        answered!("filter_email", size, |v| flag(v).to_vec(), filter::email(black_box(value.as_bytes())));
    }
    for (size, value) in [("short", "http://example.com/p?q=1#f"), ("long", long_url.as_str())] {
        answered!("filter_url", size, |v| flag(v).to_vec(), filter::url(black_box(value.as_bytes())));
        answered!(
            "parse_url",
            size,
            |v| {
                let url = v.unwrap();
                joined(&[url.host.unwrap(), url.path.unwrap(), url.query.unwrap(), url.fragment.unwrap()])
            },
            url::parse_url(black_box(value.as_bytes()))
        );
    }
    for (size, format, arguments) in [
        ("short", "%d items in %s", &[Scalar::Int(3), Scalar::String(b"a cart")][..]),
        ("long", format_long.as_str(), arguments_long.as_slice()),
    ] {
        answered!(
            "sprintf",
            size,
            |v| v.unwrap(),
            format::sprintf(black_box(format.as_bytes()), black_box(arguments), &mut |_| {})
        );
    }
    for (size, value) in [("short", 0.5), ("long", 0.123_456_789)] {
        case("sqrt", size, None, || math::sqrt(black_box(value)));
        case("atan2", size, None, || math::atan2(black_box(value), black_box(3.5)));
        case("ceil", size, None, || math::ceil(black_box(value)));
        answered!("is_nan", size, |v| flag(v).to_vec(), math::is_nan(black_box(value)));
        case("sin", size, None, || math::sin(black_box(value)));
        for (name, function) in [
            ("acos", math::acos as fn(f64) -> f64),
            ("asin", math::asin as fn(f64) -> f64),
            ("atan", math::atan as fn(f64) -> f64),
            ("atanh", math::atanh as fn(f64) -> f64),
            ("cos", math::cos as fn(f64) -> f64),
            ("cosh", math::cosh as fn(f64) -> f64),
            ("exp", math::exp as fn(f64) -> f64),
            ("log10", math::log10 as fn(f64) -> f64),
            ("sinh", math::sinh as fn(f64) -> f64),
            ("tan", math::tan as fn(f64) -> f64),
            ("tanh", math::tanh as fn(f64) -> f64),
            ("asinh", math::asinh as fn(f64) -> f64),
            ("expm1", math::expm1 as fn(f64) -> f64),
            ("log1p", math::log1p as fn(f64) -> f64),
            ("deg2rad", math::deg2rad as fn(f64) -> f64),
            ("rad2deg", math::rad2deg as fn(f64) -> f64),
        ] {
            case(name, size, None, || function(black_box(value)));
        }
        case("acosh", size, None, || math::acosh(black_box(value + 1.0)));
        case("fmod", size, None, || math::fmod(black_box(100.5), black_box(value)));
        case("fpow", size, None, || black_box(value).powf(black_box(3.5)));
        case("hypot", size, None, || black_box(value).hypot(black_box(3.5)));
        case("pi", size, None, || std::f64::consts::PI);
        case("log", size, None, || math::log(black_box(value), None).unwrap_or_default());
        let rounded = format!("{:.6}", math::round(value, 2, math::RoundingMode::HalfAwayFromZero));
        batch("round", size, rounded.as_bytes(), || {
            math::round(black_box(value), black_box(2), math::RoundingMode::HalfAwayFromZero)
        });
        case("random_int", size, None, || random::random_int(black_box(1), black_box(1_000_000)));
    }
    for (size, value) in [("short", 255), ("long", i64::MAX)] {
        answered!("intdiv", size, |v| text(v.unwrap_or_default()), math::intdiv(black_box(value), 7));
        answered!("dechex", size, |v| v, math::dechex(black_box(value)));
        answered!("decbin", size, |v| v, math::decbin(black_box(value)));
        answered!("decoct", size, |v| v, math::decoct(black_box(value)));
    }
    for (size, value) in [("short", "ff"), ("long", "7fffffffffffff")] {
        answered!("hexdec", size, |v| scalar(v), math::hexdec(black_box(value.as_bytes()), &mut |_| {}));
        answered!("base_convert", size, |v| v.unwrap_or_default(), {
            math::base_convert(black_box(value.as_bytes()), 16, 36, &mut |_| {})
        });
    }
    answered!("abs", "short", |v| scalar(v), math::abs_int(black_box(-5)));
    answered!("abs", "long", |v| scalar(Scalar::Float(v)), math::abs_float(black_box(-5.5)));
    for (size, value) in [("short", 3.7), ("long", -1e15 + 0.5)] {
        answered!("floor", size, |v| format!("{v:.1}").into_bytes(), math::floor(black_box(value)));
        answered!("is_finite", size, |v| flag(v).to_vec(), math::is_finite(black_box(value)));
    }
    for (size, list) in [("short", &[3i64, 1, 2][..]), ("long", numbers.as_slice())] {
        answered!("max", size, |v| text(v.unwrap()), math::max(black_box(list)));
        answered!("min", size, |v| text(v.unwrap()), math::min(black_box(list)));
    }
    for (size, value) in [("short", Scalar::Int(42)), ("long", Scalar::Float(1.0 / 3.0))] {
        answered!("strval", size, |v| v, number::strval(black_box(value), &mut |_| {}));
    }
    for (size, value) in [("short", "12.5"), ("long", digits.as_str())] {
        answered!("is_numeric", size, |v| flag(v).to_vec(), number::is_numeric(black_box(value.as_bytes())));
    }
    for (size, value) in [("short", "42"), ("long", "   -123456789012345 apples and pears")] {
        answered!("intval", size, |v| text(v), number::intval(black_box(value.as_bytes()), 10));
    }
    for (size, format, list) in [("short", "N", &values[1..2]), ("long", "N100", values.as_slice())] {
        let packed = pack::pack(format.as_bytes(), list, &mut warn).unwrap();
        answered!("pack", size, |v| v.unwrap(), pack::pack(format.as_bytes(), black_box(list), &mut |_| {}));
        answered!(
            "unpack",
            size,
            |v| joined(
                &v.unwrap()
                    .unwrap()
                    .iter()
                    .map(|(_, value)| if let Mixed::Int(value) = value { value.to_string() } else { String::new() })
                    .collect::<Vec<_>>()
            ),
            pack::unpack(format.as_bytes(), black_box(&packed), 0, &mut |_| {})
        );
    }
    for (size, length) in [("short", 16), ("long", 4096)] {
        case("random_bytes", size, None, || random::random_bytes(black_box(length)));
    }
    for (size, count) in [("short", 3), ("long", 1000)] {
        let array = Array::list((0..count).map(Mixed::Int));
        let last = Mixed::Int(count - 1);
        let other = Array::list((0..count).map(Mixed::Int));
        answered!("in_array", size, |v| flag(v).to_vec(), array::in_array(black_box(&last), &array, true));
        answered!("array_search", size, |v| flag(v.is_some()).to_vec(), array::array_search(&last, &array, true));
        answered!("array_keys", size, |v| text(v.len() as i64), array::array_keys(black_box(&array), None, false));
        answered!("array_values", size, |v| text(v.len() as i64), array::array_values(black_box(&array)));
        answered!("array_merge", size, |v| text(v.len() as i64), array::array_merge(&[array.clone(), other.clone()]));
        answered!("array_reverse", size, |v| text(v.len() as i64), array::array_reverse(black_box(&array), false));
        answered!("array_slice", size, |v| text(v.len() as i64), array::array_slice(&array, 1, None, false));
        answered!("array_flip", size, |v| text(v.len() as i64), array::array_flip(black_box(&array), &mut |_| {}));
        answered!(
            "array_fill_keys",
            size,
            |v| text(v.len() as i64),
            array::array_fill_keys(&array, &last, &mut |_| {})
        );
        answered!(
            "array_combine",
            size,
            |v| text(v.unwrap().len() as i64),
            array::array_combine(black_box(&array), &other, &mut |_| {})
        );
        answered!("array_implode", size, |v| v, array::implode(b",", black_box(&array), &mut |_| {}));
        let changed = |edit: &dyn Fn(&mut Array)| {
            let mut copy = array.clone();
            edit(&mut copy);
            copy.len() as i64
        };
        answered!("array_pop", size, |v| text(v), changed(&|copy| _ = copy.pop()));
        answered!("array_shift", size, |v| text(v), changed(&|copy| _ = array::array_shift(copy)));
        answered!(
            "array_unshift",
            size,
            |v| text(v),
            changed(&|copy| array::array_unshift(copy, std::slice::from_ref(&last)))
        );
        answered!(
            "array_splice",
            size,
            |v| text(v),
            changed(&|copy| _ = array::array_splice(copy, 1, Some(1), &other))
        );
        let others = [other.clone()];
        answered!("array_diff", size, |v| text(v.len() as i64), array::array_diff(&array, &others, &mut |_| {}));
        answered!("array_diff_key", size, |v| text(v.len() as i64), array::array_diff_key(&array, &others));
        answered!("array_unique", size, |v| text(v.len() as i64), array::array_unique(&array, &mut |_| {}));
        answered!("array_pad", size, |v| text(v.unwrap().len() as i64), array::array_pad(&array, count + 2, &last));
        answered!("array_replace", size, |v| text(v.len() as i64), array::array_replace(&array, &others));
        answered!("array_replace_recursive", size, |v| text(v.len() as i64), {
            array::array_replace_recursive(&array, &others)
        });
        answered!("array_merge_recursive", size, |v| text(v.len() as i64), array::array_merge_recursive(&others));
        answered!("array_is_list", size, |v| flag(v).to_vec(), array::array_is_list(black_box(&array)));
        answered!("array_count_values", size, |v| text(v.len() as i64), {
            array::array_count_values(&array, &mut |_| {})
        });
        answered!("array_fill", size, |v| text(v.unwrap().len() as i64), array::array_fill(0, count, &last));
        answered!("array_chunk", size, |v| text(v.unwrap().len() as i64), array::array_chunk(&array, 10, false));
        answered!("array_map", size, |v| text(v.len() as i64), {
            array::array_map(&mut |args| args[0].clone(), &array)
        });
        answered!("array_filter", size, |v| text(v.len() as i64), {
            array::array_filter(&array, None, array::Given::Value)
        });
        answered!("array_reduce", size, |v| text(v.to_bool().into()), {
            array::array_reduce(&array, &mut |args| args[1].clone(), Mixed::Null)
        });
        answered!("array_find", size, |v| flag(v.is_some()).to_vec(), {
            array::array_find(&array, &mut |args| Mixed::Bool(args[0].identical(&last)), true)
        });
    }
    tables();
    sorts();
    web();
    multibyte();
    converters();
    named_cases();
    direct_cases();
    stored();
    classes();
}

/// Building, reading, `isset` and `foreach` of 1,000 entries, keyed by ints that are no list and by `string`s.
fn tables() {
    let words: Vec<Text> = (0..1000).map(|n| Text::new(format!("key{n}").into_bytes())).collect();
    for size in ["int", "string"] {
        let key = |n: i64| if size == "int" { Key::Word(n * 7) } else { key_of(&words[n as usize]) };
        let build = || {
            let mut array = Array::new();
            for n in 0..1000 {
                array.insert(key(n), Mixed::Int(n));
            }
            array
        };
        let array = build();
        case("table_build", size, None, build);
        case("table_read", size, None, || {
            (0..1000).filter_map(|n| array.get(&key(n))).filter(|value| matches!(value, Mixed::Int(_))).count()
        });
        case("table_isset", size, None, || {
            (0..1000).filter(|&n| array.get(&key(n)).is_some_and(|value| !matches!(value, Mixed::Null))).count()
        });
        // What a compiled `foreach` runs: each step writes the key and the value, and lets go of them after it.
        case("table_foreach", size, None, || {
            let (mut at, mut key_slot, mut value_slot) = (0, [0; 2], [0; 2]);
            // SAFETY: the copy of the array is never dropped, so `array` stays its one holder.
            let walked = || ManuallyDrop::new(unsafe { std::ptr::read(&raw const array) });
            while compiled::sharp_array_next(walked(), &mut at, &mut key_slot, &mut value_slot) {
                black_box((&key_slot, &value_slot));
                value::give_up(key_slot);
                value::give_up(value_slot);
            }
        });
    }
}

fn scalar(value: Scalar) -> Vec<u8> {
    match value {
        Scalar::Int(value) => value.to_string().into_bytes(),
        Scalar::Float(value) => value.to_string().into_bytes(),
        _ => Vec::new(),
    }
}

/// Sorting a copy of a list of ints and of `string`s, in no order.
fn sorts() {
    for (size, count) in [("short", 3), ("long", 1000)] {
        let ints = Array::list((0..count).map(|n| Mixed::Int((n * 7919) % 10_007)));
        let strings = Array::list((0..count).map(|n| Mixed::text(format!("key{}", (n * 7919) % 10_007).as_bytes())));
        for (name, array) in [("sort_ints", &ints), ("sort_strings", &strings)] {
            case(name, size, None, || {
                let mut copy = array.clone();
                sort::sort(&mut copy, sort::SORT_REGULAR, &mut |_| {});
                copy
            });
        }
        case("ksort", size, None, || {
            let mut copy = ints.clone();
            sort::ksort(&mut copy, sort::SORT_REGULAR, &mut |_| {});
            copy
        });
        compared_cases(size, &ints);
        case("array_rand", size, None, || array::array_rand(black_box(&ints), 2));
        let mut named = Array::new();
        for n in 0..count {
            named.insert(Key::Text(Text::new(format!("Key{n}").into_bytes())), Mixed::Int(n));
        }
        case("array_change_key_case", size, None, || array::array_change_key_case(black_box(&named), false));
        case("usort", size, None, || {
            let mut copy = ints.clone();
            sort::usort(&mut copy, &mut |args| match args {
                [one, two] => Mixed::Int(one.compare(two) as i64),
                _ => Mixed::Null,
            });
            copy
        });
    }
}

/// The functions that compare two arrays by the caller's functions, each with one array against itself.
fn compared_cases(size: &str, ints: &Array) {
    let both = |given: &[Mixed]| match given {
        [one, two] => Mixed::Int(one.compare(two) as i64),
        _ => Mixed::Null,
    };
    let arrays = [ints.clone(), ints.clone()];
    let by = |matched, values: bool, keys: bool, walk: Walk| {
        let (mut of_values, mut of_keys, mut warn) = (both, both, |_: &str| {});
        let compared = array::Compared {
            values: values.then_some(&mut of_values as &mut array::Callback<'_>),
            keys: keys.then_some(&mut of_keys as &mut array::Callback<'_>),
            warn: &mut warn,
        };
        walk(matched, black_box(&arrays), compared)
    };
    for (name, matched, values, keys) in [
        ("array_udiff", array::Matched::Value, true, false),
        ("array_diff_ukey", array::Matched::Key, false, true),
        ("array_diff_uassoc", array::Matched::Entry, false, true),
        ("array_udiff_uassoc", array::Matched::Entry, true, true),
    ] {
        case(name, size, None, || by(matched, values, keys, array::array_udiff));
    }
    for (name, matched, values, keys) in [
        ("array_uintersect", array::Matched::Value, true, false),
        ("array_intersect_ukey", array::Matched::Key, false, true),
        ("array_intersect_uassoc", array::Matched::Entry, false, true),
        ("array_uintersect_uassoc", array::Matched::Entry, true, true),
    ] {
        case(name, size, None, || by(matched, values, keys, array::array_uintersect));
    }
    for (name, everywhere) in [("array_udiff_assoc", false), ("array_uintersect_assoc", true)] {
        case(name, size, None, || {
            array::array_udiff_assoc(black_box(&arrays[0]), &arrays[1..], &mut { both }, everywhere)
        });
    }
}

type Walk = fn(array::Matched, &[Array], array::Compared<'_, '_, '_>) -> Array;

/// The INI text the two `parse_ini` rows read.
fn settings(data: &[u8], size: &str) -> Vec<u8> {
    let section = [b"[section]\nname = \"", data, b"\"\nflags[] = on\n"].concat();

    section.repeat(if size == "short" { 1 } else { 20 })
}

/// Escaping, stripping and query text, of a short and a long input.
fn web() {
    let flags = html::ENT_QUOTES | html::ENT_SUBSTITUTE;
    for (size, count) in [("short", 1), ("long", 200)] {
        let page = "<a href=\"/x?a=1&b=2\">Caf\u{E9}'s menu</a> today ".repeat(count).into_bytes();
        let escaped = htmlspecialchars_of(&page, flags);
        let query = "name=Caf%C3%A9+menu&tags[]=a&tags[]=b&page=2&".repeat(count.min(50)).into_bytes();
        case("htmlspecialchars", size, None, || {
            html::htmlspecialchars(black_box(&page), flags, None, true, &mut |_| {}).into_owned()
        });
        case("htmlentities", size, None, || {
            html::htmlentities(black_box(&page), flags, None, true, &mut |_| {}).into_owned()
        });
        case("htmlspecialchars_decode", size, None, || {
            html::htmlspecialchars_decode(black_box(&escaped), flags).into_owned()
        });
        case("html_entity_decode", size, None, || {
            html::html_entity_decode(black_box(&escaped), flags, None, &mut |_| {}).into_owned()
        });
        case("strip_tags", size, None, || sharp_runtime::string::strip_tags(black_box(&page), None));
        case("urlencode", size, None, || url::urlencode(black_box(&page)));
        case("urldecode", size, None, || url::urldecode(black_box(&query)));
        case("parse_str", size, None, || url::parse_str(black_box(&query), &mut |_| {}));
        let parsed = url::parse_str(&query, &mut |_| {});
        case("http_build_query", size, None, || {
            url::http_build_query(black_box(&parsed), b"", None, url::PHP_QUERY_RFC1738, &mut |_| {})
        });
    }
}

fn htmlspecialchars_of(page: &[u8], flags: i64) -> Vec<u8> {
    html::htmlspecialchars(page, flags, None, true, &mut |_| {}).into_owned()
}

fn multibyte() {
    for (size, count) in [("short", 1), ("long", 200)] {
        let text = "Héllo, PHP# wörld! 世界 ".repeat(count).into_bytes();
        let spaced = [b"  \t".as_slice(), &text, b" \n "].concat();
        // Compiled code holds each as a `string`, which keeps whether it is UTF-8, and names the encoding.
        let (held, spaced) = (Text::new(text.clone()), Text::new(spaced));
        let (world, php, one) =
            (Text::new("世界".as_bytes().to_vec()), Text::new(b"PHP".to_vec()), Text::new("世".as_bytes().to_vec()));
        let utf8 = Some(&b"UTF-8"[..]);
        case("mb_strlen", size, None, || mb::mb_strlen(black_box(&held), utf8, &mut |_| {}));
        case("mb_substr", size, None, || mb::mb_substr(black_box(&held), 7, Some(8), utf8, &mut |_| {}));
        case("mb_strpos", size, None, || mb::mb_strpos(black_box(&held), &world, 0, utf8, &mut |_| {}));
        case("mb_stripos", size, None, || mb::mb_stripos(black_box(&text), "WÖRLD".as_bytes(), 0, None, &mut |_| {}));
        case("mb_strrpos", size, None, || mb::mb_strrpos(black_box(&held), &php, 0, utf8, &mut |_| {}));
        case("mb_strstr", size, None, || mb::mb_strstr(black_box(&held), "世".as_bytes(), false, None, &mut |_| {}));
        case("mb_substr_count", size, None, || mb::mb_substr_count(black_box(&held), b"l", None, &mut |_| {}));
        case("mb_str_split", size, None, || mb::mb_str_split(black_box(&held), 1, utf8, &mut |_| {}));
        case("mb_strtoupper", size, None, || mb::mb_strtoupper(black_box(&held), utf8, &mut |_| {}));
        case("mb_strtolower", size, None, || mb::mb_strtolower(black_box(&held), utf8, &mut |_| {}));
        case("mb_convert_case", size, None, || {
            mb::mb_convert_case(black_box(&held), mb::MB_CASE_TITLE, utf8, &mut |_| {})
        });
        case("mb_ucfirst", size, None, || mb::mb_ucfirst(black_box(&held), utf8, &mut |_| {}));
        case("mb_trim", size, None, || mb::mb_trim(black_box(&spaced), None, None, &mut |_| {}));
        case("mb_ltrim", size, None, || mb::mb_ltrim(black_box(&spaced), None, None, &mut |_| {}));
        case("mb_rtrim", size, None, || mb::mb_rtrim(black_box(&spaced), None, None, &mut |_| {}));
        case("mb_lcfirst", size, None, || mb::mb_lcfirst(black_box(&held), utf8, &mut |_| {}));
        case("normalizer_normalize", size, None, || {
            normalizer::normalizer_normalize(black_box(&text), normalizer::FORM_C).map(|held| held.map(Cow::into_owned))
        });
        case("mb_str_pad", size, None, || {
            mb::mb_str_pad(black_box(&held), 24 * count as i64, "·".as_bytes(), 1, utf8, &mut |_| {})
        });
        case("mb_strwidth", size, None, || mb::mb_strwidth(black_box(&text), None, &mut |_| {}));
        case("mb_strimwidth", size, None, || {
            mb::mb_strimwidth(black_box(&text), 0, 12 * count as i64, b"...", None, &mut |_| {})
        });
        case("mb_strcut", size, None, || mb::mb_strcut(black_box(&text), 2, Some(16), None, &mut |_| {}));
        let value = Mixed::text(&text);
        case("mb_check_encoding", size, None, || mb::mb_check_encoding(black_box(&value), None, &mut |_| {}));
        case("mb_scrub", size, None, || mb::mb_scrub(black_box(&held), None, &mut |_| {}));
        case("mb_ord", size, None, || mb::mb_ord(black_box(&one), utf8, &mut |_| {}));
        case("mb_chr", size, None, || mb::mb_chr(black_box(0x4E16), None, &mut |_| {}));
        let from = Mixed::text(b"UTF-8");
        case("mb_convert_encoding", size, None, || {
            mb::mb_convert_encoding(black_box(&value), b"UTF-16LE", Some(&from), &mut |_| {})
        });
        case("mb_detect_encoding", size, None, || mb::mb_detect_encoding(black_box(&text), None, false, &mut |_| {}));
    }
}

/// ext/iconv on 18 and on 4 800 characters, and what reads back one setting or the last error.
fn converters() {
    for (size, count) in [("short", 1), ("long", 200)] {
        let text = "Héllo, PHP# wörld! 世界 ".repeat(count).into_bytes();
        answered!("iconv", size, |v| v.unwrap(), iconv::iconv(b"UTF-8", b"UTF-16LE", black_box(&text)));
        case("iconv_strlen", size, None, || iconv::iconv_strlen(black_box(&text), b"UTF-8"));
        case("iconv_substr", size, None, || iconv::iconv_substr(black_box(&text), 7, Some(8), b"UTF-8"));
    }
    case("date", "short", None, || date::date(black_box(b"Y-m-d H:i:s"), black_box(1_798_113_600)));
    case("date_default_timezone_get", "short", None, date::default_zone);
    case("mb_internal_encoding", "short", None, mb::mb_internal_encoding);
    case("preg_last_error", "short", None, pcre::preg_last_error);
    case("preg_last_error_msg", "short", None, || pcre::preg_last_error_msg(pcre::preg_last_error()));
}

/// What compiled PHP calls a `ctype_` function of a `string` by.
type Test = extern "C" fn(Text) -> bool;

/// The functions compiled PHP calls directly, each given a holder of its own of the value, as compiled code gives it.
fn direct_cases() {
    let text = |bytes: &'static [u8]| Text::new(bytes.to_vec());
    let (hello, escaped) = (text(b"Hello"), text(b"a\\tb\\n"));
    case("lcfirst", "short", None, || functions::sharp_php_lcfirst(black_box(&hello).clone()));
    case("stripcslashes", "short", None, || functions::sharp_php_stripcslashes(black_box(&escaped).clone()));
    let address = text(b"192.168.10.1");
    case("ip2long", "short", None, || network::ip2long(black_box(&address)));
    let packed = text(b"\xc0\xa8\x0a\x01");
    case("inet_ntop", "short", None, || network::inet_ntop(black_box(&packed)).map(Text::new));
    case("ob_get_level", "short", None, || functions::sharp_ob_get_level());
    let classes: [(&str, Test, &[u8]); 4] = [
        ("ctype_alpha", functions::sharp_php_ctype_alpha, b"Sharp"),
        ("ctype_upper", functions::sharp_php_ctype_upper, b"SHARP"),
        ("ctype_xdigit", functions::sharp_php_ctype_xdigit, b"c0ffee"),
        ("ctype_space", functions::sharp_php_ctype_space, b" \t\n"),
    ];
    for (name, test, given) in classes {
        let given = Text::new(given.to_vec());
        case(name, "short", None, || test(black_box(&given).clone()));
    }
}

/// The most called functions that no other row times, each called by its row, as compiled code that names it does.
fn named_cases() {
    names::declare_interface(b"BenchShape", &[]);
    names::declare_class(b"BenchBase", std::ptr::null(), None, std::ptr::null(), b"", &[]);
    names::declare_class(b"BenchChild", std::ptr::null(), None, std::ptr::null(), b"BenchBase", &[]);
    names::declare_interfaces(b"BenchChild", &[b"BenchShape".to_vec()]);
    let rows: [(&str, Vec<Mixed>); 11] = [
        ("filter_var", vec![Mixed::text(b"user@example.com"), Mixed::Int(274)]),
        ("microtime", vec![Mixed::Bool(true)]),
        ("is_a", vec![Mixed::text(b"BenchChild"), Mixed::text(b"BenchBase"), Mixed::Bool(true)]),
        ("is_subclass_of", vec![Mixed::text(b"BenchChild"), Mixed::text(b"BenchBase")]),
        ("interface_exists", vec![Mixed::text(b"BenchShape")]),
        ("class_implements", vec![Mixed::text(b"BenchChild")]),
        ("is_iterable", vec![Mixed::Array(Array::list([Mixed::Int(1)]))]),
        ("count_chars", vec![Mixed::text(b"Hello, PHP# world!"), Mixed::Int(3)]),
        ("strtotime", vec![Mixed::text(b"2027-01-01 00:00:00")]),
        ("posix_geteuid", vec![]),
        ("array_first", vec![Mixed::Array(Array::list([Mixed::Int(1)]))]),
    ];
    for (name, arguments) in rows {
        let number = library::row(name.as_bytes()).expect("a function the library holds");
        case(name, "short", None, || {
            // On the stack, as compiled code passes them. A null past the arguments holds nothing.
            let words: [names::Words; 3] =
                std::array::from_fn(|at| names::Words::new(arguments.get(at).cloned().unwrap_or(Mixed::Null)));
            // SAFETY: the function gives one holder of its result, which this takes once.
            let returned = unsafe { library::sharp_library_row(black_box(number), words.as_ptr(), arguments.len()) };
            // SAFETY: the entry gave these words, whose holder nothing took.
            unsafe { returned.take() }
        });
    }
}

fn classes() {
    for (size, count) in [("short", 8), ("long", 1000)] {
        let digits = Mixed::text(&b"7".repeat(count));
        case("ctype_digit", size, None, || sharp_runtime::ctype::ctype_digit(black_box(&digits)));
    }
}

fn stored() {
    for (size, count) in [("short", 8i64), ("long", 1000)] {
        let numbers = Array::list((0..count).map(Mixed::Int));
        let words = Mixed::Array(Array::list((0..count).map(|at| Mixed::text(format!("it's {at}").as_bytes()))));
        let text = b"abcdefgh".repeat(count as usize);
        case("array_sum", size, None, || array::array_sum(black_box(&numbers), &mut |_| {}));
        case("array_product", size, None, || array::array_product(black_box(&numbers), &mut |_| {}));
        case("md5", size, None, || hash::md5(black_box(&text), false));
        case("serialize", size, None, || sharp_runtime::var::serialize(black_box(&words)));
        case("var_export", size, None, || sharp_runtime::var::var_export(black_box(&words), true));
        case("print_r", size, None, || sharp_runtime::var::print_r(black_box(&words), true));
        case("var_dump", size, None, || {
            sharp_runtime::console::ob_start();
            sharp_runtime::var::var_dump(black_box(&words));
            sharp_runtime::console::ob_get_clean()
        });
    }
    let array = Array::list([Mixed::Int(1)]);
    case("array_key_first", "short", None, || array::array_key_first(black_box(&array)));
    case("gettype", "short", None, || black_box(&Mixed::Int(1)).gettype());
    case("is_infinite", "short", None, || math::is_infinite(black_box(1.5)));
    case("ob_get_clean", "short", None, || {
        sharp_runtime::console::ob_start();
        sharp_runtime::console::sharp_console_write_int(black_box(1));
        sharp_runtime::console::ob_get_clean()
    });
    case("ini_get", "short", None, || sharp_runtime::ini::ini_get(black_box(b"memory_limit")));
    case("ini_set", "short", None, || sharp_runtime::ini::ini_set(black_box(b"precision"), b"14"));
    case("error_reporting", "short", None, || sharp_runtime::ini::error_reporting(black_box(None)));
    case("extension_loaded", "short", None, || sharp_runtime::ini::extension_loaded(black_box(b"ctype")));
    case("memory_get_usage", "short", None, sharp_runtime::memory::memory_get_usage);
    case("memory_get_peak_usage", "short", None, sharp_runtime::memory::memory_get_peak_usage);
    case("gc_collect_cycles", "short", None, sharp_runtime::cycles::gc_collect_cycles);
    let opened =
        sharp_runtime::stream::fopen(b"/etc/passwd", b"r", &mut |_| {}).map(sharp_runtime::resource::Resource::new);
    let resource = opened.map_or(sharp_runtime::mixed::Mixed::Null, sharp_runtime::mixed::Mixed::Resource);
    case("is_resource", "short", None, || sharp_runtime::resource::is_resource(black_box(&resource)));
    case("gc_status", "short", None, sharp_runtime::cycles::gc_status);
    case("gc_disable", "short", None, sharp_runtime::cycles::gc_disable);
    case("mt_rand", "short", None, || sharp_runtime::mt::mt_rand_between(1, black_box(1000)));
    case("getrusage", "short", None, || clock::getrusage(black_box(0)));
    let sentence = b"The quick brown fox sat over the lazy dog";
    case("strcmp", "short", None, || string::strcmp(black_box(b"abcdef"), black_box(b"abcdeg")));
    case("strncasecmp", "short", None, || string::strncasecmp(black_box(b"ABCDEF"), black_box(b"abcdeg"), 6));
    case("wordwrap", "short", None, || string::wordwrap(black_box(sentence), 15, b"\n", false));
    case("wordwrap", "long", None, || string::wordwrap(black_box(sentence), 8, b"<br>", true));
    case("strnatcasecmp", "short", None, || string::natural_order(black_box(b"img12"), black_box(b"IMG10"), true));
    case("levenshtein", "short", None, || string::levenshtein(black_box(b"kitten"), black_box(b"sitting"), 1, 1, 1));
    case("number_format", "short", None, || math::number_format(black_box(1_234_567.891), 2, b".", b","));
    for (size, times) in [("short", 1), ("long", 20)] {
        let (text, format) = ("123 abc ".repeat(times), "%d %s ".repeat(times));
        case("sscanf", size, None, || {
            let mut read = Vec::with_capacity(2 * times);
            scan::scan(black_box(text.as_bytes()), black_box(format.as_bytes()), |_, value| read.push(value));
            read
        });
    }
    let ten = Array::list((0..10).map(Mixed::Int));
    let five = [Array::list((0..5).map(Mixed::Int))];
    case("array_intersect", "short", None, || array::array_intersect(black_box(&ten), &five, &mut |_| {}));
    case("array_diff_assoc", "short", None, || array::array_diff_assoc(black_box(&ten), &five, &mut |_| {}));
    case("array_intersect_key", "short", None, || array::array_intersect_key(black_box(&ten), &five));
    let id = key_of(&Text::new(b"id".to_vec()));
    let rows = Array::list((0..10).map(|at| {
        let mut row = Array::new();
        row.insert(id.clone(), Mixed::Int(at));
        Mixed::Array(row)
    }));
    for (size, start, end) in [
        ("short", Mixed::Int(0), Mixed::Int(9)),
        ("long", Mixed::Int(0), Mixed::Int(999)),
        ("text", Mixed::text(b"a"), Mixed::text(b"z")),
    ] {
        case("range", size, None, || array::range(black_box(&start), black_box(&end), None, &mut |_| {}));
    }
    case("array_column", "short", None, || array::array_column(black_box(&rows), Some(&id), None, &mut |_| {}));
}
