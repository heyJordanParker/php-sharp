//! The rows of ext/standard's and ext/posix's smaller functions.

use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::ToSocketAddrs;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use super::Function;
use super::Given;
use super::Refusal;
use super::array_of;
use super::at;
use super::bytes;
use super::int;
use super::or_false;
use super::streamed;
use super::written;
use crate::compiled::key_value;
use crate::console;
use crate::date;
use crate::file;
use crate::handlers;
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::process;
use crate::string;
use crate::value::Key;
use crate::value::Text;
use crate::zlib;

/// `DateTimeZone::ALL` and `DateTimeZone::ALL_WITH_BC`.
const ALL_ZONES: i64 = 0x7ff;
const ALL_ZONES_WITH_BC: i64 = 0xfff;

pub(super) const STANDARD: &[(&str, Function)] = &[
    ("gzcompress(string $data, int $level=, int $encoding=)", gzcompress),
    ("gzuncompress(string $data, int $max_length=)", gzuncompress),
    ("current(array|object $array)", |a| Ok(pointed(a, "current")?.map_or(Mixed::Bool(false), |(_, value)| value))),
    ("key(array|object $array)", |a| Ok(pointed(a, "key")?.map_or(Mixed::Null, |(key, _)| key_value(&key)))),
    ("array_first(array $array)", |a| Ok(array_of(at(a, 0))?.first().map_or(Mixed::Null, |(_, value)| value))),
    ("array_last(array $array)", |a| Ok(array_of(at(a, 0))?.last().map_or(Mixed::Null, |(_, value)| value))),
    ("is_iterable(mixed $value)", |a| traversed(at(a, 0), "is_iterable")),
    ("is_countable(mixed $value)", |a| traversed(at(a, 0), "is_countable")),
    ("lcfirst(string $string)", |a| {
        let mut text = bytes(at(a, 0));
        if let Some(first) = text.first_mut() {
            first.make_ascii_lowercase();
        }

        Ok(written(text))
    }),
    ("stripcslashes(string $string)", |a| Ok(written(string::stripcslashes(&bytes(at(a, 0)))))),
    ("count_chars(string $string, int $mode=)", count_chars),
    ("ip2long(string $ip)", |a| {
        let address = String::from_utf8(bytes(at(a, 0))).ok().and_then(|text| text.parse::<Ipv4Addr>().ok());

        Ok(or_false(address.map(|address| Mixed::Int(i64::from(u32::from(address))))))
    }),
    ("long2ip(int $ip)", |a| {
        let address = Ipv4Addr::from(int(at(a, 0)) as u32);

        Ok(written(address.to_string().into_bytes()))
    }),
    ("php_uname(string $mode=)", |a| {
        let mode = a.first().map(bytes).unwrap_or_else(|| b"a".to_vec());
        let [mode @ (b'a' | b's' | b'n' | b'r' | b'v' | b'm')] = mode[..] else {
            let why = "php_uname(): Argument #1 ($mode) must be one of \"a\", \"m\", \"n\", \"r\", \"s\", or \"v\"";

            return Err((b"ValueError", why.to_owned()));
        };

        Ok(written(process::php_uname(mode)))
    }),
    ("posix_getpid()", |_| Ok(Mixed::Int(process::getmypid()))),
    ("posix_getppid()", |_| Ok(Mixed::Int(i64::from(std::os::unix::process::parent_id())))),
    ("posix_getuid()", |_| Ok(Mixed::Int(process::getuid()))),
    ("posix_geteuid()", |_| Ok(Mixed::Int(process::geteuid()))),
    ("posix_getgid()", |_| Ok(Mixed::Int(process::getgid()))),
    ("posix_getegid()", |_| Ok(Mixed::Int(process::getegid()))),
    ("posix_getpwuid(int $user_id)", |a| {
        Ok(or_false(process::getpwuid(int(at(a, 0))).map(|account| {
            let fields = [
                ("name", written(account.name)),
                ("passwd", written(account.password)),
                ("uid", Mixed::Int(account.uid)),
                ("gid", Mixed::Int(account.gid)),
                ("gecos", written(account.comment)),
                ("dir", written(account.folder)),
                ("shell", written(account.shell)),
            ];
            let mut array = Array::new();
            for (name, value) in fields {
                array.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
            }

            Mixed::Array(array)
        })))
    }),
    ("stream_socket_sendto($socket, string $data, int $flags=, string $address=)", |a| {
        if a.get(3).map(bytes).is_some_and(|address| !address.is_empty()) {
            let why = "stream_socket_sendto() to an address is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        let (data, urgent) = (bytes(at(a, 1)), a.get(2).map_or(0, int) & 1 != 0);
        let sent = streamed(a, "stream_socket_sendto", |open| open.send(&data, urgent))?;

        Ok(or_false(sent.map(|sent| Mixed::Int(sent as i64))))
    }),
    ("sys_getloadavg()", |_| {
        Ok(or_false(process::getloadavg().map(|loads| Mixed::Array(Array::list(loads.map(Mixed::Float))))))
    }),
    ("gethostbynamel(string $hostname)", |a| Ok(gethostbynamel(&bytes(at(a, 0))))),
    ("get_include_path()", |_| {
        Ok(or_false(ini::ini_get(b"include_path").filter(|path| !path.is_empty()).map(written)))
    }),
    ("ignore_user_abort(?bool $enable=)", |a| {
        let before = ini::ini_get(b"ignore_user_abort").unwrap_or_default();
        if let Some(enable) = a.first().filter(|enable| !matches!(enable, Mixed::Null)) {
            // It takes any text, so there is no refusal to tell.
            let _ = ini::ini_set(b"ignore_user_abort", if enable.to_bool() { b"1" } else { b"0" });
        }

        Ok(Mixed::Int(i64::from(before == b"1")))
    }),
    ("gettimeofday(bool $as_float=)", |a| Ok(gettimeofday(a.first().is_some_and(Mixed::to_bool)))),
    ("stream_set_timeout($stream, int $seconds, int $microseconds=)", |a| {
        let seconds = u64::try_from(int(at(a, 1))).unwrap_or_default();
        let micros = u64::try_from(a.get(2).map_or(0, int)).unwrap_or_default();
        let wait = Duration::from_secs(seconds).saturating_add(Duration::from_micros(micros));

        Ok(Mixed::Bool(streamed(a, "stream_set_timeout", |open| open.stream_set_timeout(wait))?))
    }),
    ("stream_set_chunk_size($stream, int $size)", |a| {
        let size = usize::try_from(int(at(a, 1))).ok().filter(|&size| size > 0);
        let Some(size) = size else {
            let why = "stream_set_chunk_size(): Argument #2 ($size) must be greater than 0";

            return Err((b"ValueError", why.to_owned()));
        };
        let before = streamed(a, "stream_set_chunk_size", |open| open.stream_set_chunk_size(size))?;

        Ok(Mixed::Int(before as i64))
    }),
    // PHP's command line runs with no opcache, so nothing is cached and there is no status to tell.
    ("opcache_get_status(bool $include_scripts=)", |_| Ok(Mixed::Bool(false))),
    ("opcache_invalidate(string $filename, bool $force=)", |_| Ok(Mixed::Bool(false))),
    ("opcache_is_script_cached(string $filename)", |_| Ok(Mixed::Bool(false))),
    // Nor has it an upload, a session no one started or a header to send.
    ("is_uploaded_file(path $filename)", |_| Ok(Mixed::Bool(false))),
    ("move_uploaded_file(path $from, path $to)", |_| Ok(Mixed::Bool(false))),
    ("session_status()", |_| Ok(Mixed::Int(1))),
    ("headers_list()", |_| Ok(Mixed::Array(Array::new()))),
    // The allocator gives its pages back by itself.
    ("gc_mem_caches()", |_| Ok(Mixed::Int(0))),
    // A program run from a command line has no connection to lose, and reads no php.ini.
    ("connection_aborted()", |_| Ok(Mixed::Int(0))),
    ("connection_status()", |_| Ok(Mixed::Int(0))),
    ("php_ini_loaded_file()", |_| Ok(Mixed::Bool(false))),
    ("php_ini_scanned_files()", |_| Ok(Mixed::Bool(false))),
    ("stream_get_line($stream, int $length, string $ending=)", |a| {
        let Ok(length) = usize::try_from(int(at(a, 1))) else {
            let why = "stream_get_line(): Argument #2 ($length) must be greater than or equal to 0";

            return Err((b"ValueError", why.to_owned()));
        };
        let ending = a.get(2).map(bytes).unwrap_or_default();
        let most = if length == 0 { 8192 } else { length };
        let line = streamed(a, "stream_get_line", |open| open.stream_get_line(most, &ending))?;

        Ok(or_false(line.map(written)))
    }),
    ("umask(?int $mask=)", |a| {
        let mask = a.first().filter(|mask| !matches!(mask, Mixed::Null)).map(int);

        Ok(Mixed::Int(process::umask(mask)))
    }),
    ("is_executable(string $filename)", |a| Ok(Mixed::Bool(file::is_executable(&bytes(at(a, 0)))))),
    ("ob_get_level()", |_| Ok(Mixed::Int(console::ob_get_level()))),
    ("ob_end_flush()", |_| Ok(Mixed::Bool(console::ob_end_flush(&mut names::warn)))),
    ("timezone_identifiers_list(int $timezoneGroup=, ?string $countryCode=)", |a| {
        let group = a.first().map_or(ALL_ZONES, int);
        if group != ALL_ZONES && group != ALL_ZONES_WITH_BC {
            let why = "timezone_identifiers_list() of one group or country is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        let zones = date::timezone_identifiers_list(group == ALL_ZONES_WITH_BC);

        Ok(Mixed::Array(Array::list(zones.iter().map(|zone| Mixed::text(zone.as_bytes())))))
    }),
];

/// `is_iterable` and `is_countable`. No native class says yet which interfaces it has, so an object isn't answered.
fn traversed(value: &Mixed, function: &str) -> Given {
    match value {
        Mixed::Object(_) => Err((b"Error", format!("{function}() of an object is not answered yet"))),
        value => Ok(Mixed::Bool(matches!(value, Mixed::Array(_)))),
    }
}

/// PHP's `count_chars`: how often each byte is in a text, or which bytes are.
fn count_chars(a: &[Mixed]) -> Given {
    let mode = a.get(1).map_or(0, int);
    if !(0..=4).contains(&mode) {
        let why = "count_chars(): Argument #2 ($mode) must be between 0 and 4 (inclusive)";

        return Err((b"ValueError", why.to_owned()));
    }
    let mut counts = [i64::default(); 256];
    for byte in bytes(at(a, 0)) {
        counts[usize::from(byte)] += 1;
    }
    let listed = (u8::MIN..=u8::MAX).zip(counts);
    if mode >= 3 {
        let kept = listed.filter(|&(_, count)| (count != 0) == (mode == 3));

        return Ok(written(kept.map(|(byte, _)| byte).collect()));
    }
    let mut counted = Array::new();
    for (byte, count) in listed {
        if mode == 0 || (count != 0) == (mode == 1) {
            counted.insert(Key::Word(i64::from(byte)), Mixed::Int(count));
        }
    }

    Ok(Mixed::Array(counted))
}

/// The entry an array's internal pointer stands at.
fn pointed(a: &[Mixed], function: &str) -> Result<Option<(Key, Mixed)>, Refusal> {
    let Some(Mixed::Array(array)) = a.first() else {
        return Err((b"Error".as_slice(), format!("{function}() of an object is not answered yet")));
    };

    Ok(array.current())
}

/// PHP's `gettimeofday`: the seconds since 1970 as a float, or with the default zone's offset from UTC.
fn gettimeofday(as_float: bool) -> Mixed {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    if as_float {
        return Mixed::Float(since.as_secs_f64());
    }
    let seconds = since.as_secs() as i64;
    let zoned =
        |format: &[u8]| String::from_utf8_lossy(&date::date(format, seconds)).parse::<i64>().unwrap_or_default();
    let fields = [
        ("sec", seconds),
        ("usec", i64::from(since.subsec_micros())),
        ("minuteswest", -zoned(b"Z") / 60),
        ("dsttime", zoned(b"I")),
    ];
    let mut array = Array::new();
    for (name, value) in fields {
        array.insert(Key::Text(Text::new(name.as_bytes().to_vec())), Mixed::Int(value));
    }

    Mixed::Array(array)
}

/// PHP's `gethostbynamel`: the IPv4 addresses of the host, in the order the system gives them.
fn gethostbynamel(host: &[u8]) -> Mixed {
    if host.len() > 255 {
        names::warn("gethostbynamel(): Host name cannot be longer than 255 characters");

        return Mixed::Bool(false);
    }
    let found = std::str::from_utf8(host).ok().and_then(|host| (host, 0).to_socket_addrs().ok());
    let Some(found) = found else {
        return Mixed::Bool(false);
    };
    let mut addresses: Vec<Ipv4Addr> = Vec::new();
    for address in found {
        if let IpAddr::V4(address) = address.ip()
            && !addresses.contains(&address)
        {
            addresses.push(address);
        }
    }

    Mixed::Array(Array::list(addresses.into_iter().map(|address| written(address.to_string().into_bytes()))))
}

fn gzcompress(a: &[Mixed]) -> Given {
    let level = a.get(1).map_or(-1, int);
    let encoding = a.get(2).map_or(zlib::ENCODING_DEFLATE, int);
    let refused = |why: &str| Err((b"ValueError".as_slice(), format!("gzcompress(): Argument {why}")));
    if !(-1..=9).contains(&level) {
        return refused("#2 ($level) must be between -1 and 9");
    }
    if ![zlib::ENCODING_RAW, zlib::ENCODING_GZIP, zlib::ENCODING_DEFLATE].contains(&encoding) {
        return refused(
            "#3 ($encoding) must be one of ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP, or ZLIB_ENCODING_DEFLATE",
        );
    }

    Ok(compressed("gzcompress", zlib::encode(&bytes(at(a, 0)), level as i32, encoding as i32)))
}

fn gzuncompress(a: &[Mixed]) -> Given {
    let Ok(most) = usize::try_from(a.get(1).map_or(0, int)) else {
        let why = "gzuncompress(): Argument #2 ($max_length) must be greater than or equal to 0";

        return Err((b"ValueError", why.to_owned()));
    };

    Ok(compressed("gzuncompress", zlib::decode(&bytes(at(a, 0)), zlib::ENCODING_DEFLATE as i32, most)))
}

/// What zlib gave, or `false` with its text as PHP warns it.
fn compressed(function: &str, answer: Result<Vec<u8>, String>) -> Mixed {
    match answer {
        Ok(data) => written(data),
        Err(why) => {
            names::raise_error(handlers::E_WARNING, &format!("{function}(): {why}"));
            Mixed::Bool(false)
        }
    }
}
