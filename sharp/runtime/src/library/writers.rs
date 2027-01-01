//! PHP's functions that write a variable they are given, which their rows mark with `&`. A writing parameter with a
//! `=` after it is only written, so a call doesn't read what its variable held.

use super::Given;
use super::array_of;
use super::at;
use super::bytes;
use super::call;
use super::called;
use super::float;
use super::int;
use super::streamed;
use super::value_error;
use super::written;
use crate::ValueError;
use crate::array;
use crate::value::no_object_key;
use std::os::fd::RawFd;
use std::time::Duration;

use crate::child;
use crate::child::Descriptor;
use crate::child::Program;
use crate::child::Setting;
use crate::compiled::key_value;
use crate::ini;
use crate::mbstring;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mt;
use crate::names;
use crate::number::is_numeric;
use crate::pcre;
use crate::process;
use crate::resource::Resource;
use crate::scan;
use crate::shared::Shared;
use crate::socket;
use crate::sort;
use crate::stream;
use crate::string;
use crate::url;
use crate::value::Key;
use crate::value::Text;

/// A function that writes the arguments its row marks with `&`.
pub(super) type Writer = fn(&mut [Mixed]) -> Given;

const PATTERN_ORDER: i64 = 1;
const SET_ORDER: i64 = 2;
const OFFSET_CAPTURE: i64 = 256;
const SPLIT_OFFSET_CAPTURE: i64 = 4;
const UNMATCHED_AS_NULL: i64 = 512;

pub(super) const WRITERS: &[(&str, Writer)] = &[
    ("reset(array|object &$array)", |a| moved(a, "reset", Array::rewind)),
    ("end(array|object &$array)", |a| moved(a, "end", Array::seek_last)),
    ("next(array|object &$array)", |a| moved(a, "next", Array::forward)),
    ("prev(array|object &$array)", |a| moved(a, "prev", Array::backward)),
    ("sort(array &$array, int $flags=)", |a| sorted(a, sort::sort, 0)),
    ("rsort(array &$array, int $flags=)", |a| sorted(a, sort::rsort, 0)),
    ("asort(array &$array, int $flags=)", |a| sorted(a, sort::asort, 0)),
    ("arsort(array &$array, int $flags=)", |a| sorted(a, sort::arsort, 0)),
    ("ksort(array &$array, int $flags=)", |a| sorted(a, sort::ksort, 0)),
    ("krsort(array &$array, int $flags=)", |a| sorted(a, sort::krsort, 0)),
    ("natsort(array &$array)", |a| sorted(a, sort::asort, sort::SORT_NATURAL)),
    ("natcasesort(array &$array)", |a| sorted(a, sort::asort, sort::SORT_NATURAL | sort::SORT_FLAG_CASE)),
    ("usort(array &$array, callable $callback)", |a| compared(a, sort::usort)),
    ("uasort(array &$array, callable $callback)", |a| compared(a, sort::uasort)),
    ("uksort(array &$array, callable $callback)", |a| compared(a, sort::uksort)),
    ("shuffle(array &$array)", shuffle),
    ("array_pop(array &$array)", |a| Ok(held(a)?.pop().unwrap_or(Mixed::Null))),
    ("array_push(array &$array, mixed ...$values)", array_push),
    ("array_shift(array &$array)", |a| Ok(array::array_shift(held(a)?).unwrap_or(Mixed::Null))),
    ("array_unshift(array &$array, mixed ...$values)", array_unshift),
    ("array_splice(array &$array, int $offset, ?int $length=, mixed $replacement=)", array_splice),
    ("array_walk(array|object &$array, callable $callback, mixed $arg=)", |a| walk(a, "array_walk", false)),
    ("array_walk_recursive(array|object &$array, callable $callback, mixed $arg=)", |a| {
        walk(a, "array_walk_recursive", true)
    }),
    ("settype(mixed &$var, string $type)", settype),
    ("exec(path $command, mixed &$output=, &$result_code=)", exec),
    ("stream_select(mixed &$read, mixed &$write, mixed &$except, ?int $seconds, ?int $microseconds=)", stream_select),
    (
        "proc_open(array|string $command, array $descriptor_spec, &$pipes=, ?string $cwd=, ?array $env_vars=, \
         ?array $options=)",
        proc_open,
    ),
    ("system(path $command, &$result_code=)", system),
    ("fsockopen(string $hostname, int $port=, &$error_code=, &$error_message=, ?float $timeout=)", fsockopen),
    (
        "stream_socket_client(string $address, &$error_code=, &$error_message=, ?float $timeout=, int $flags=, \
         $context=)",
        stream_socket_client,
    ),
    (
        "stream_socket_server(string $address, &$error_code=, &$error_message=, int $flags=, $context=)",
        stream_socket_server,
    ),
    ("stream_socket_accept($socket, ?float $timeout=, &$peer_name=)", stream_socket_accept),
    ("pcntl_sigprocmask(int $mode, array $signals, &$old_signals=)", pcntl_sigprocmask),
    ("sscanf(string $string, string $format, mixed &...$vars=)", sscanf),
    ("fscanf($stream, string $format, mixed &...$vars=)", fscanf),
    ("flock($stream, int $operation, &$would_block=)", flock),
    ("passthru(path $command, &$result_code=)", passthru),
    ("parse_str(string $string, &$result=)", |a| {
        let [text, result, ..] = a else {
            return Err((b"ArgumentCountError", "parse_str() expects exactly 2 arguments, 1 given".to_owned()));
        };
        *result = Mixed::Array(url::parse_str(&bytes(text), &mut names::warn));

        Ok(Mixed::Null)
    }),
    ("mb_parse_str(string $string, &$result)", |a| {
        let [text, result, ..] = a else {
            return Err((b"ArgumentCountError", "mb_parse_str() expects exactly 2 arguments, 1 given".to_owned()));
        };
        let parsed = Mixed::Array(url::parse_str(&bytes(text), &mut names::warn));
        // A program takes its input as UTF-8, which is written in the internal encoding.
        let internal = mbstring::mb_internal_encoding();
        let from = Mixed::text(b"UTF-8");
        let converted = mbstring::mb_convert_encoding(&parsed, internal, Some(&from), &mut names::warn);
        *result = converted.map_err(|error| (b"ValueError".as_slice(), error.0))?.unwrap_or(parsed);

        mbstring::took_input();

        Ok(Mixed::Bool(true))
    }),
    ("str_replace(array|string $search, array|string $replace, string|array $subject, &$count=)", str_replace),
    ("str_ireplace(array|string $search, array|string $replace, string|array $subject, &$count=)", str_ireplace),
    ("preg_match(string $pattern, string $subject, &$matches=, int $flags=, int $offset=)", preg_match),
    ("preg_match_all(string $pattern, string $subject, &$matches=, int $flags=, int $offset=)", preg_match_all),
    (
        "preg_replace(array|string $pattern, array|string $replacement, array|string $subject, int $limit=, &$count=)",
        preg_replace,
    ),
    (
        "preg_replace_callback(array|string $pattern, callable $callback, array|string $subject, int $limit=, &$count=, \
         int $flags=)",
        preg_replace_callback,
    ),
    (
        "preg_replace_callback_array(array $pattern, array|string $subject, int $limit=, &$count=, int $flags=)",
        preg_replace_callback_array,
    ),
];

fn refused(why: &str) -> (&'static [u8], String) {
    (b"ValueError", format!("proc_open(): Argument #2 ($descriptor_spec) {why}"))
}

/// The word at `place` of a descriptor, which `name` says.
fn word(descriptor: &Array, place: i64, name: &str) -> Result<Vec<u8>, (&'static [u8], String)> {
    descriptor
        .get(&Key::Word(place))
        .map(|word| bytes(&word))
        .ok_or_else(|| (b"ValueError".as_slice(), format!("Missing {name}")))
}

/// What one entry of `$descriptor_spec` asks for, or `None` once it has warned that it can't be had.
fn descriptor(entry: &Mixed) -> Result<Option<Descriptor>, (&'static [u8], String)> {
    let listed = match entry {
        Mixed::Resource(resource) => {
            let file = resource.with(|stream| stream.duplicate()).flatten();
            let why = "proc_open(): supplied resource is not a valid stream resource";

            return file
                .map(|file| Some(Descriptor::File(file)))
                .ok_or_else(|| (b"TypeError".as_slice(), why.to_owned()));
        }
        Mixed::Array(listed) => listed,
        _ => return Err(refused("must only contain arrays and streams")),
    };
    let kind = word(listed, 0, "handle qualifier")?;

    Ok(match kind.as_slice() {
        b"pipe" => Some(Descriptor::Pipe { read: !word(listed, 1, "mode parameter for 'pipe'")?.starts_with(b"w") }),
        b"null" => Some(Descriptor::Null),
        b"file" => {
            let path = word(listed, 1, "file name parameter for 'file'")?;
            let mode = word(listed, 2, "mode parameter for 'file'")?;
            let opened = stream::fopen(&path, &mode, &mut |why| names::warn(&why.replacen("fopen(", "proc_open(", 1)));

            opened.and_then(|opened| opened.duplicate()).map(Descriptor::File)
        }
        b"redirect" => match listed.get(&Key::Word(1)) {
            Some(Mixed::Int(target)) => Some(Descriptor::Redirect(target)),
            Some(other) => {
                let why = format!("Redirection target must be of type int, {} given", names::type_name(&other));

                return Err((b"ValueError", why));
            }
            None => return Err((b"ValueError", "Missing redirection target".to_owned())),
        },
        b"socket" | b"pty" => {
            return Err((b"Error", "proc_open() of a socket or a terminal is not answered yet".to_owned()));
        }
        other => {
            let other = String::from_utf8_lossy(other);
            names::warn(&format!("proc_open(): {other} is not a valid descriptor spec/mode"));
            None
        }
    })
}

fn proc_open(arguments: &mut [Mixed]) -> Given {
    if arguments.len() < 3 {
        let why = format!("proc_open() expects at least 3 arguments, {} given", arguments.len());

        return Err((b"ArgumentCountError", why));
    }
    let program = match at(arguments, 0) {
        Mixed::Array(listed) => {
            let mut words = Vec::with_capacity(listed.len());
            for (_, word) in listed.iter() {
                let word = bytes(&word);
                if word.contains(&0) {
                    let why = format!("Command array element {} contains a null byte", words.len() + 1);

                    return Err((b"ValueError", why));
                }
                if words.is_empty() && word.is_empty() {
                    let why = "First element must contain a non-empty program name";

                    return Err((b"ValueError", why.to_owned()));
                }
                words.push(word);
            }
            if words.is_empty() {
                let why = "proc_open(): Argument #1 ($command) must not be empty";

                return Err((b"ValueError", why.to_owned()));
            }
            Program::Listed(words)
        }
        line => Program::Line(bytes(line)),
    };
    let Mixed::Array(spec) = at(arguments, 1) else {
        return Err(refused("must be of type array"));
    };
    let set = |value: Option<&Mixed>| value.filter(|value| !matches!(value, Mixed::Null)).cloned();
    let mut setting = Setting { folder: set(arguments.get(3)).map(|folder| bytes(&folder)), ..Setting::default() };
    if let Some(Mixed::Array(environment)) = arguments.get(4) {
        let lines = environment.iter().filter_map(|(name, value)| {
            let value = bytes(&value);
            if value.is_empty() {
                return None;
            }

            Some(match name {
                Key::Text(name) => [&*name, b"=", &value].concat(),
                Key::Word(_) => value,
                Key::Object(_) => no_object_key(),
            })
        });
        setting.environment = Some(lines.collect());
    }
    if let Some(Mixed::Array(options)) = arguments.get(5) {
        let group = options.get(&Key::Text(Text::new(b"create_process_group".to_vec())));
        setting.group = group.is_some_and(|group| group.to_bool());
    }
    let mut descriptors = Vec::new();
    for (number, entry) in spec.iter() {
        let Key::Word(number) = number else {
            return Err(refused("must be an integer indexed array"));
        };
        let Some(found) = descriptor(&entry)? else {
            return Ok(Mixed::Bool(false));
        };
        descriptors.push((number, found));
    }
    let Some(opened) = child::proc_open(&program, descriptors, &setting, &mut names::warn) else {
        return Ok(Mixed::Bool(false));
    };
    let mut pipes = Array::new();
    let mut held = Vec::new();
    for (number, stream) in opened.pipes {
        let pipe = Resource::new(stream);
        held.push(pipe.clone());
        pipes.insert(Key::Word(number), Mixed::Resource(pipe));
    }
    if let Some(written) = arguments.get_mut(2) {
        *written = Mixed::Array(pipes);
    }

    Ok(Mixed::Resource(Resource::process(opened.process, held)))
}

/// The streams of one of `stream_select`'s arrays, each under its key with the descriptor to watch.
fn watched(array: &Mixed) -> Vec<(Key, Mixed, RawFd, bool)> {
    let Mixed::Array(array) = array else {
        return Vec::new();
    };
    let streams = array.iter().filter_map(|(key, value)| {
        let Mixed::Resource(resource) = &value else {
            return None;
        };
        let (descriptor, buffered) = resource.with(|stream| (stream.descriptor(), stream.buffered()))?;

        Some((key, value.clone(), descriptor, buffered))
    });

    streams.collect()
}

/// Leaves in the array the streams `kept` says, under their keys.
fn keep(place: &mut Mixed, streams: Vec<(Key, Mixed, RawFd, bool)>, kept: impl Fn(RawFd, bool) -> bool) {
    if matches!(place, Mixed::Null) {
        return;
    }
    let mut left = Array::new();
    for (key, value, descriptor, buffered) in streams {
        if kept(descriptor, buffered) {
            left.insert(key, value);
        }
    }
    *place = Mixed::Array(left);
}

fn stream_select(arguments: &mut [Mixed]) -> Given {
    let [read, write, except, rest @ ..] = arguments else {
        let why = format!("stream_select() expects at least 4 arguments, {} given", arguments.len());

        return Err((b"ArgumentCountError", why));
    };
    let streams = [watched(read), watched(write), watched(except)];
    if streams.iter().all(Vec::is_empty) {
        return Err((b"ValueError", "No stream arrays were passed".to_owned()));
    }
    let set = |place: usize| rest.get(place).filter(|value| !matches!(value, Mixed::Null)).map(int);
    let (seconds, microseconds) = (set(0), set(1));
    let refused = |why: &str| Err((b"ValueError".as_slice(), format!("stream_select(): Argument #{why}")));
    let wait = match seconds {
        None if microseconds.is_some_and(|microseconds| microseconds != 0) => {
            return refused("5 ($microseconds) must be null when argument #4 ($seconds) is null");
        }
        None => None,
        Some(seconds) if seconds < 0 => return refused("4 ($seconds) must be greater than or equal to 0"),
        Some(_) if microseconds.is_some_and(|microseconds| microseconds < 0) => {
            return refused("5 ($microseconds) must be greater than or equal to 0");
        }
        Some(seconds) => Some((seconds, microseconds.unwrap_or(0))),
    };
    let [readable, writable, excepted] = streams;
    // As PHP does, bytes already read make their streams ready with no wait.
    let waiting = readable.iter().filter(|(.., buffered)| *buffered).count();
    if waiting > 0 {
        keep(read, readable, |_, buffered| buffered);
        keep(write, Vec::new(), |_, _| false);
        keep(except, Vec::new(), |_, _| false);

        return Ok(Mixed::Int(waiting as i64));
    }
    let listed = |streams: &[(Key, Mixed, RawFd, bool)]| streams.iter().map(|stream| stream.2).collect();
    let mut sets = [listed(&readable), listed(&writable), listed(&excepted)];
    match stream::select(&mut sets, wait) {
        Ok(count) => {
            let [can_read, can_write, raised] = sets;
            keep(read, readable, |descriptor, _| can_read.contains(&descriptor));
            keep(write, writable, |descriptor, _| can_write.contains(&descriptor));
            keep(except, excepted, |descriptor, _| raised.contains(&descriptor));

            Ok(Mixed::Int(count))
        }
        Err(error) => {
            let number = error.raw_os_error().unwrap_or(0);
            let why = crate::file::reason(&error);
            names::warn(&format!("stream_select(): Unable to select [{number}]: {why}"));

            Ok(Mixed::Bool(false))
        }
    }
}

/// The command of `function`, run, with its exit code written where the program asked for it.
fn ran(function: &str, arguments: &mut [Mixed], code_at: usize) -> Result<Option<Vec<u8>>, (&'static [u8], String)> {
    let command = bytes(at(arguments, 0));
    if command.is_empty() {
        return Err((b"ValueError", format!("{function}(): Argument #1 ($command) must not be empty")));
    }
    let Some(ran) = child::shell(function, &command, &mut names::warn) else {
        return Ok(None);
    };
    if let Some(code) = arguments.get_mut(code_at) {
        *code = Mixed::Int(ran.code);
    }

    Ok(Some(ran.output))
}

/// A line without the white space C's `isspace` names at its end.
fn line_end_trimmed(line: &[u8]) -> &[u8] {
    let kept = line.iter().rposition(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0B' | b'\x0C'));

    &line[..kept.map_or(0, |last| last + 1)]
}

fn lines(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split_inclusive(|&byte| byte == b'\n').map(line_end_trimmed)
}

fn exec(arguments: &mut [Mixed]) -> Given {
    let Some(output) = ran("exec", arguments, 2)? else {
        return Ok(Mixed::Bool(false));
    };
    if let Some(held) = arguments.get_mut(1) {
        let mut listed = match held {
            Mixed::Array(listed) => listed.clone(),
            _ => Array::new(),
        };
        for line in lines(&output) {
            listed.push(Mixed::text(line));
        }
        *held = Mixed::Array(listed);
    }

    Ok(Mixed::text(lines(&output).last().unwrap_or_default()))
}

fn system(arguments: &mut [Mixed]) -> Given {
    let Some(output) = ran("system", arguments, 1)? else {
        return Ok(Mixed::Bool(false));
    };
    crate::console::write(|out| out.write_all(&output));

    Ok(Mixed::text(lines(&output).last().unwrap_or_default()))
}

fn passthru(arguments: &mut [Mixed]) -> Given {
    let Some(output) = ran("passthru", arguments, 1)? else {
        return Ok(Mixed::Bool(false));
    };
    crate::console::write(|out| out.write_all(&output));

    Ok(Mixed::Null)
}

fn flock(arguments: &mut [Mixed]) -> Given {
    let operation = int(at(arguments, 1));
    let act = match operation & 3 {
        1 => libc::LOCK_SH,
        2 => libc::LOCK_EX,
        3 => libc::LOCK_UN,
        _ => {
            let why = "flock(): Argument #2 ($operation) must be one of LOCK_SH, LOCK_EX, or LOCK_UN";

            return Err((b"ValueError", why.to_owned()));
        }
    };
    let waits = if operation & 4 == 0 { 0 } else { libc::LOCK_NB };
    let (locked, held) = super::streamed(arguments, "flock", |open| open.flock(act | waits))?;
    if let Some(would_block) = arguments.get_mut(2) {
        *would_block = Mixed::Int(i64::from(held));
    }

    Ok(Mixed::Bool(locked))
}

/// The array the first argument holds, which the function changes.
fn held(arguments: &mut [Mixed]) -> Result<&mut Array, (&'static [u8], String)> {
    match arguments.first_mut() {
        Some(Mixed::Array(array)) => Ok(array),
        _ => Err((b"TypeError", "An argument must be of type array".to_owned())),
    }
}

fn sorted(arguments: &mut [Mixed], sort: fn(&mut Array, i64, &mut crate::Warn<'_>), flags: i64) -> Given {
    let flags = arguments.get(1).map_or(flags, int);
    sort(held(arguments)?, flags, &mut names::warn);

    Ok(Mixed::Bool(true))
}

fn compared(arguments: &mut [Mixed], sort: fn(&mut Array, &mut array::Callback<'_>)) -> Given {
    let callback = at(arguments, 1).clone();
    let array = held(arguments)?;
    called(&callback, |compare| {
        sort(array, compare);

        Mixed::Bool(true)
    })
}

/// PHP's `array_walk`, whose callback takes each value, its key, and the argument given. A callback that takes the value
/// by reference writes the entry.
fn walk(a: &mut [Mixed], function: &str, deep: bool) -> Given {
    let (callback, more) = (at(a, 1).clone(), a.get(2).cloned());
    let Some(Mixed::Array(array)) = a.first_mut() else {
        return Err((b"Error", format!("{function}() of an object is not answered yet")));
    };
    let writes = names::references(&callback) & 1 != 0;
    for (key, value) in array.clone().iter() {
        if deep && matches!(value, Mixed::Array(_)) {
            let mut deeper = vec![value, callback.clone()];
            deeper.extend(more.clone());
            walk(&mut deeper, function, deep)?;
            if writes {
                array.insert(key, deeper.swap_remove(0));
            }
            continue;
        }
        let shared = writes.then(|| Shared::new(value.clone()));
        let passed = shared.clone().map_or(value, Shared::into_value);
        let arguments = [passed, key_value(&key)].into_iter().chain(more.clone()).collect();
        call(&callback, arguments)?;
        if let Some(shared) = shared {
            array.insert(key, shared.get());
        }
    }

    Ok(Mixed::Bool(true))
}

fn shuffle(arguments: &mut [Mixed]) -> Given {
    let array = held(arguments)?;
    let mut values: Vec<Mixed> = array.iter().map(|(_, value)| value).collect();
    for left in (1..values.len()).rev() {
        let picked = mt::mt_rand_between(0, left as i64).map_err(value_error)?;
        values.swap(left, usize::try_from(picked).unwrap_or(0));
    }
    *array = Array::from(values);

    Ok(Mixed::Bool(true))
}

fn sscanf(arguments: &mut [Mixed]) -> Given {
    let text = bytes(at(arguments, 0));

    scanned(arguments, &text, "sscanf")
}

fn fscanf(arguments: &mut [Mixed]) -> Given {
    let line = streamed(arguments, "fscanf", stream::Stream::fgets)?;

    line.map_or(Ok(Mixed::Bool(false)), |line| scanned(arguments, &line, "fscanf"))
}

/// Reads `text` under the format of the second argument, into the variables after it or else into an array.
fn scanned(arguments: &mut [Mixed], text: &[u8], function: &str) -> Given {
    let format = bytes(at(arguments, 1));
    let variables = arguments.get_mut(2..).unwrap_or_default();
    let ended = |variables: usize| if variables == 0 { Mixed::Null } else { Mixed::Int(-1) };
    let fields = match scan::fields(&format, variables.len()) {
        Ok(fields) => fields,
        Err(scan::Refused::Value(why)) => return Err((b"ValueError", why)),
        Err(scan::Refused::Warning(why)) => {
            names::warn(&format!("{function}(): {why}"));

            return Ok(ended(variables.len()));
        }
    };
    let mut found = vec![Mixed::Null; if variables.is_empty() { fields } else { 0 }];
    let into = if variables.is_empty() { &mut *found } else { &mut *variables };
    let made = scan::scan(text, &format, |place, value| {
        if let Some(slot) = into.get_mut(place) {
            *slot = match value {
                scan::Scanned::Int(value) => Mixed::Int(value),
                scan::Scanned::Float(value) => Mixed::Float(value),
                scan::Scanned::Text(value) => written(value),
            };
        }
    });

    Ok(match made {
        None => ended(variables.len()),
        Some(_) if variables.is_empty() => Mixed::Array(Array::list(found)),
        Some(made) => Mixed::Int(made as i64),
    })
}

fn pcntl_sigprocmask(arguments: &mut [Mixed]) -> Given {
    let refused = |why: String| (b"ValueError".as_slice(), format!("pcntl_sigprocmask(): Argument #{why}"));
    let mode = int(at(arguments, 0));
    let modes = [libc::SIG_BLOCK, libc::SIG_UNBLOCK, libc::SIG_SETMASK];
    let Some(mode) = modes.into_iter().find(|&held| i64::from(held) == mode) else {
        return Err(refused("1 ($mode) must be one of SIG_BLOCK, SIG_UNBLOCK, or SIG_SETMASK".to_owned()));
    };
    let given = array_of(at(arguments, 1))?;
    if given.is_empty() && mode != libc::SIG_SETMASK {
        return Err(refused("2 ($signals) must not be empty".to_owned()));
    }
    let mut signals = Vec::with_capacity(given.len());
    for (_, value) in given.iter() {
        let numeric = match &value {
            Mixed::String(text) => is_numeric(text),
            Mixed::Array(_) | Mixed::Object(_) => false,
            _ => true,
        };
        if !numeric {
            let held = names::type_name(&value);
            let why = format!("pcntl_sigprocmask(): Argument #2 ($signals) signals must be of type int, {held} given");

            return Err((b"TypeError", why));
        }
        let signal = int(&value);
        if !(1..process::SIGNALS).contains(&signal) {
            return Err(refused(format!("2 ($signals) signals must be between 1 and {}", process::SIGNALS - 1)));
        }
        signals.push(signal as i32);
    }
    match process::sigprocmask(mode, &signals) {
        Ok(old) => {
            if let Some(slot) = arguments.get_mut(2) {
                *slot = Mixed::Array(Array::list(old.into_iter().map(|signal| Mixed::Int(i64::from(signal)))));
            }

            Ok(Mixed::Bool(true))
        }
        Err(error) => {
            names::warn(&format!("pcntl_sigprocmask(): {error}"));

            Ok(Mixed::Bool(false))
        }
    }
}

/// The seconds an argument gives, or the ones `default_socket_timeout` sets.
fn waited(arguments: &[Mixed], place: usize) -> Duration {
    let set = || {
        let set = ini::ini_get(b"default_socket_timeout").unwrap_or_default();

        std::str::from_utf8(&set).ok().and_then(|set| set.parse().ok()).unwrap_or(60.0)
    };
    let seconds = arguments.get(place).filter(|held| !matches!(held, Mixed::Null)).map_or_else(set, float);

    Duration::try_from_secs_f64(seconds).unwrap_or(Duration::from_secs(u64::from(u32::MAX)))
}

/// The stream a socket opened as, or false with a warning and why in the arguments at `told`.
fn opened(
    arguments: &mut [Mixed],
    told: usize,
    socket: Result<stream::Stream, socket::Failed>,
    function: &str,
    address: &str,
) -> Mixed {
    let failed = socket.as_ref().err();
    let code = failed.map_or(0, |failed| failed.code);
    let message = failed.map_or_else(String::new, |failed| failed.message.clone());
    if let Some(failed) = failed {
        if failed.lookup {
            names::warn(&format!("{function}(): {message}"));
        }
        names::warn(&format!("{function}(): Unable to connect to {address} ({message})"));
    }
    if let Some(slot) = arguments.get_mut(told) {
        *slot = Mixed::Int(code);
    }
    if let Some(slot) = arguments.get_mut(told + 1) {
        *slot = written(message.into_bytes());
    }

    socket.map_or(Mixed::Bool(false), |socket| Mixed::Resource(Resource::new(socket)))
}

fn fsockopen(arguments: &mut [Mixed]) -> Given {
    let host = bytes(at(arguments, 0));
    let port = arguments.get(1).map_or(-1, int);
    let address = if port > 0 { [host.as_slice(), b":", port.to_string().as_bytes()].concat() } else { host.clone() };
    let socket = socket::connect(&address, waited(arguments, 4), waited(arguments, usize::MAX));
    let named = format!("{}:{port}", String::from_utf8_lossy(&host));

    Ok(opened(arguments, 2, socket, "fsockopen", &named))
}

fn stream_socket_client(arguments: &mut [Mixed]) -> Given {
    let address = bytes(at(arguments, 0));
    let socket = socket::connect(&address, waited(arguments, 3), waited(arguments, usize::MAX));
    let named = String::from_utf8_lossy(&address);

    Ok(opened(arguments, 1, socket, "stream_socket_client", &named))
}

fn stream_socket_server(arguments: &mut [Mixed]) -> Given {
    let address = bytes(at(arguments, 0));
    let socket = socket::listen(&address);
    let named = String::from_utf8_lossy(&address);

    Ok(opened(arguments, 1, socket, "stream_socket_server", &named))
}

fn stream_socket_accept(arguments: &mut [Mixed]) -> Given {
    let (limit, wait) = (waited(arguments, 1), waited(arguments, usize::MAX));
    let taken = streamed(arguments, "stream_socket_accept", |listener| {
        socket::accept(listener, limit, wait).map(|taken| (socket::name(&taken, true), taken))
    })?;
    match taken {
        Ok((peer, taken)) => {
            if let Some(slot) = arguments.get_mut(2) {
                *slot = peer.map_or(Mixed::Null, written);
            }

            Ok(Mixed::Resource(Resource::new(taken)))
        }
        Err(failed) => {
            names::warn(&format!("stream_socket_accept(): Accept failed: {}", failed.message));

            Ok(Mixed::Bool(false))
        }
    }
}

fn array_push(arguments: &mut [Mixed]) -> Given {
    let values = arguments.get(1..).unwrap_or_default().to_vec();
    let array = held(arguments)?;
    for value in values {
        array.push(value);
    }

    Ok(Mixed::Int(array.len() as i64))
}

fn array_unshift(arguments: &mut [Mixed]) -> Given {
    let values = arguments.get(1..).unwrap_or_default().to_vec();
    let array = held(arguments)?;
    array::array_unshift(array, &values);

    Ok(Mixed::Int(array.len() as i64))
}

fn array_splice(arguments: &mut [Mixed]) -> Given {
    let offset = int(at(arguments, 1));
    let length = super::given(arguments, 2).map(int);
    let replacement = match at(arguments, 3) {
        Mixed::Array(array) => array.clone(),
        Mixed::Null => Array::new(),
        one => Array::list([one.clone()]),
    };

    Ok(Mixed::Array(array::array_splice(held(arguments)?, offset, length, &replacement)))
}

fn settype(arguments: &mut [Mixed]) -> Given {
    let kind = bytes(at(arguments, 1)).to_ascii_lowercase();
    let Some(value) = arguments.first_mut() else {
        return Ok(Mixed::Bool(false));
    };
    let held = value.clone();
    *value = match kind.as_slice() {
        b"int" | b"integer" => Mixed::Int(int(&held)),
        b"float" | b"double" => Mixed::Float(super::float(&held)),
        b"bool" | b"boolean" => Mixed::Bool(held.to_bool()),
        b"string" if matches!(held, Mixed::Object(_)) => {
            let class = String::from_utf8_lossy(&names::class_of(&held, b"")).into_owned();

            return Err((b"Error", format!("Object of class {class} could not be converted to string")));
        }
        b"string" => written(bytes(&held)),
        b"null" => Mixed::Null,
        b"array" => match held {
            Mixed::Array(array) => Mixed::Array(array),
            Mixed::Null => Mixed::Array(Array::new()),
            Mixed::Object(_) => return Err((b"Error", "settype() of an object is not answered yet".to_owned())),
            one => Mixed::Array(Array::list([one])),
        },
        b"resource" => return Err(value_error(ValueError("Cannot convert to resource type"))),
        b"object" => return Err((b"Error", "settype() to an object is not answered yet".to_owned())),
        _ => return Err(value_error(ValueError("settype(): Argument #2 ($type) must be a valid type"))),
    };

    Ok(Mixed::Bool(true))
}

fn str_replace(arguments: &mut [Mixed]) -> Given {
    replacing(arguments, string::str_replace_counting)
}

fn str_ireplace(arguments: &mut [Mixed]) -> Given {
    replacing(arguments, string::str_ireplace_counting)
}

/// How one subject's texts give way, which counts them.
type Replacing = fn(&[&[u8]], &[&[u8]], &[u8], &mut usize) -> Vec<u8>;

/// `str_replace` or `str_ireplace` of `replace`, which counts what it gives way.
fn replacing(arguments: &mut [Mixed], replace_in: Replacing) -> Given {
    let list = |value: &Mixed| match value {
        Mixed::Array(array) => array.iter().map(|(_, value)| bytes(&value)).collect(),
        other => vec![bytes(other)],
    };
    let search: Vec<Vec<u8>> = list(at(arguments, 0));
    // One replacement replaces every search string.
    let replace: Vec<Vec<u8>> = match at(arguments, 1) {
        Mixed::Array(_) => list(at(arguments, 1)),
        one => vec![bytes(one); search.len()],
    };
    let search: Vec<&[u8]> = search.iter().map(Vec::as_slice).collect();
    let replace: Vec<&[u8]> = replace.iter().map(Vec::as_slice).collect();
    let mut count = 0;
    let mut replaced = |subject: &Mixed| written(replace_in(&search, &replace, &bytes(subject), &mut count));
    let answer = match at(arguments, 2) {
        Mixed::Array(subjects) => {
            let mut held = subjects.clone();
            for (key, value) in subjects.iter() {
                held.insert(key, replaced(&value));
            }
            Mixed::Array(held)
        }
        subject => replaced(subject),
    };
    if let Some(wanted) = arguments.get_mut(3) {
        *wanted = Mixed::Int(count as i64);
    }

    Ok(answer)
}

/// The value as a `string` that is searched where it is, with no copy, and keeps what was once found out of it.
fn text(value: &Mixed) -> Text {
    match value {
        Mixed::String(held) => held.clone(),
        other => Text::new(bytes(other)),
    }
}

/// The arguments of `preg_match` and `preg_match_all` after `$matches`: the flags, of those the call takes, and the
/// byte the search starts at.
fn flags_and_offset(arguments: &[Mixed], name: &str, orders: i64) -> Result<(i64, usize), (&'static [u8], String)> {
    let flags = arguments.get(3).map_or(0, int);
    if flags & !(OFFSET_CAPTURE | UNMATCHED_AS_NULL | orders) != 0 {
        let why = format!("{name}(): Argument #4 ($flags) must be a PREG_* constant");

        return Err((b"ValueError", why));
    }
    let offset = arguments.get(4).map_or(0, int);
    let length = match at(arguments, 1) {
        Mixed::String(subject) => subject.len(),
        other => bytes(other).len(),
    } as i64;
    let offset = if offset < 0 { (length + offset).max(0) } else { offset };

    Ok((flags, usize::try_from(offset).unwrap_or(0)))
}

/// What `$matches` holds for one group.
fn captured(group: Option<&[u8]>, subject: &[u8], flags: i64) -> Mixed {
    let value = match group {
        Some(value) => Mixed::text(value),
        None if flags & UNMATCHED_AS_NULL != 0 => Mixed::Null,
        None => Mixed::text(b""),
    };
    if flags & OFFSET_CAPTURE == 0 {
        return value;
    }
    let offset = group.map_or(-1, |group| (group.as_ptr() as usize - subject.as_ptr() as usize) as i64);

    Mixed::Array(Array::list([value, Mixed::Int(offset)]))
}

fn name_key(name: &[u8]) -> Key {
    Key::Text(Text::new(name.to_vec()))
}

/// The array of one match, with its first `groups` groups.
fn one_set(matched: &pcre::Matches<'_>, subject: &[u8], groups: usize, flags: i64) -> Array {
    let mut set = Array::new();
    for number in 0..groups.max(matched.groups.len()) {
        let group = matched.groups.get(number);
        let value = group.and_then(|group| group.value);
        if let Some(name) = group.and_then(|group| group.name.as_deref()) {
            let key = name_key(name);
            // Where two groups share a name, an unmatched one leaves the name's earlier value.
            if value.is_some() || set.get(&key).is_none() {
                set.insert(key, captured(value, subject, flags));
            }
        }
        set.insert(Key::Word(number as i64), captured(value, subject, flags));
    }
    if let Some(mark) = &matched.mark {
        set.insert(name_key(b"MARK"), Mixed::text(mark));
    }

    set
}

/// Sets `$matches`, where the call asked for it.
fn filled(arguments: &mut [Mixed], matches: Array) {
    if let Some(wanted) = arguments.get_mut(2) {
        *wanted = Mixed::Array(matches);
    }
}

fn preg_match(arguments: &mut [Mixed]) -> Given {
    let (flags, offset) = flags_and_offset(arguments, "preg_match", 0)?;
    let (pattern, subject) = (bytes(at(arguments, 0)), text(at(arguments, 1)));
    let Ok(found) = pcre::preg_match_from(&pattern, &subject, offset, &mut names::warn) else {
        filled(arguments, Array::new());

        return Ok(Mixed::Bool(false));
    };
    let groups = if flags & UNMATCHED_AS_NULL != 0 { pcre::preg_groups(&pattern).len() } else { 0 };
    let set = found.as_ref().map_or_else(Array::new, |matched| one_set(matched, &subject, groups, flags));
    filled(arguments, set);

    Ok(Mixed::Int(i64::from(found.is_some())))
}

fn preg_match_all(arguments: &mut [Mixed]) -> Given {
    let (flags, offset) = flags_and_offset(arguments, "preg_match_all", PATTERN_ORDER | SET_ORDER)?;
    let (pattern, subject) = (bytes(at(arguments, 0)), text(at(arguments, 1)));
    let Ok(found) = pcre::preg_match_all_from(&pattern, &subject, offset, &mut names::warn) else {
        filled(arguments, Array::new());

        return Ok(Mixed::Bool(false));
    };
    let count = found.len();
    let groups = pcre::preg_groups(&pattern);
    let matches = if flags & SET_ORDER != 0 {
        let groups = if flags & UNMATCHED_AS_NULL != 0 { groups.len() } else { 0 };
        let sets = found.iter().map(|matched| Mixed::Array(one_set(matched, &subject, groups, flags)));

        Array::list(sets)
    } else {
        let mut columns = Array::new();
        for (number, name) in groups.iter().enumerate() {
            let column = found
                .iter()
                .map(|matched| captured(matched.groups.get(number).and_then(|group| group.value), &subject, flags));
            let column = Mixed::Array(Array::list(column));
            if let Some(name) = name {
                columns.insert(name_key(name), column.clone());
            }
            columns.insert(Key::Word(number as i64), column);
        }

        columns
    };
    filled(arguments, matches);

    Ok(Mixed::Int(count as i64))
}

/// PHP's `preg_split`, which gives each piece's byte beside it where `$flags` ask.
pub(super) fn preg_split(arguments: &[Mixed]) -> Given {
    let (pattern, subject) = (bytes(at(arguments, 0)), bytes(at(arguments, 1)));
    let limit = arguments.get(2).map_or(-1, int);
    let flags = arguments.get(3).map_or(0, int);
    let Ok(pieces) = pcre::preg_split_pieces(&pattern, &subject, limit, flags, &mut names::warn) else {
        return Ok(Mixed::Bool(false));
    };
    let shape = if flags & SPLIT_OFFSET_CAPTURE == 0 { 0 } else { OFFSET_CAPTURE };

    Ok(Mixed::Array(Array::list(pieces.into_iter().map(|piece| captured(piece, &subject, shape)))))
}

/// What a replacement left, and how many matches it replaced.
type Replaced = (Vec<u8>, i64);

/// The class and the message of an error a function throws.
type Thrown = (&'static [u8], String);

/// The limit a replacement was given, which is none below 0.
fn replacements_allowed(arguments: &[Mixed], place: usize) -> i64 {
    arguments.get(place).map_or(-1, int)
}

/// Replaces in the subject at `place`, or in each of the subjects it holds, and writes how many matches were replaced
/// to the argument at `counted`. A subject whose replacement failed answers null, and is left out of an array.
fn in_subjects(
    arguments: &mut [Mixed],
    (place, counted): (usize, usize),
    mut replaced: impl FnMut(Vec<u8>) -> Result<Option<Replaced>, Thrown>,
) -> Given {
    let mut total = 0;
    let mut one = |subject: &Mixed| {
        let answer = replaced(bytes(subject))?.map(|(text, count)| {
            total += count;

            written(text)
        });

        Ok::<_, (&'static [u8], String)>(answer)
    };
    let answer = match at(arguments, place) {
        Mixed::Array(subjects) => {
            let mut answers = Array::new();
            for (key, subject) in subjects.iter() {
                if let Some(answer) = one(&subject)? {
                    answers.insert(key, answer);
                }
            }

            Mixed::Array(answers)
        }
        subject => one(subject)?.unwrap_or(Mixed::Null),
    };
    if let Some(wanted) = arguments.get_mut(counted) {
        *wanted = Mixed::Int(total);
    }

    Ok(answer)
}

/// The patterns a replacement was given: one, or each value of an array.
fn patterns(pattern: &Mixed) -> Vec<Vec<u8>> {
    match pattern {
        Mixed::Array(patterns) => patterns.iter().map(|(_, pattern)| bytes(&pattern)).collect(),
        pattern => vec![bytes(pattern)],
    }
}

/// Replaces each pattern in turn in what the one before it left, or `None` where one failed.
fn replaced_in_turn<Pattern>(
    subject: Vec<u8>,
    patterns: &[Pattern],
    mut one: impl FnMut(&Pattern, &[u8]) -> Result<Option<Replaced>, Thrown>,
) -> Result<Option<Replaced>, Thrown> {
    let mut text = subject;
    let mut total = 0;
    for pattern in patterns {
        let Some((replaced, count)) = one(pattern, &text)? else {
            return Ok(None);
        };
        text = replaced;
        total += count;
    }

    Ok(Some((text, total)))
}

fn preg_replace(arguments: &mut [Mixed]) -> Given {
    let replacements = match (at(arguments, 0), at(arguments, 1)) {
        (Mixed::Array(_), Mixed::Array(replacements)) => {
            replacements.iter().map(|(_, replacement)| bytes(&replacement)).collect()
        }
        (_, Mixed::Array(_)) => {
            let why = "preg_replace(): Argument #1 ($pattern) must be of type array when argument #2 ($replacement) is \
                       an array, string given";

            return Err((b"TypeError", why.to_owned()));
        }
        (Mixed::Array(patterns), replacement) => vec![bytes(replacement); patterns.len()],
        (_, replacement) => vec![bytes(replacement)],
    };
    // A pattern past the last replacement is replaced by nothing.
    let pairs: Vec<_> = patterns(at(arguments, 0))
        .into_iter()
        .enumerate()
        .map(|(place, pattern)| (pattern, replacements.get(place).cloned().unwrap_or_default()))
        .collect();
    let limit = replacements_allowed(arguments, 3);

    in_subjects(arguments, (2, 4), |subject| {
        replaced_in_turn(subject, &pairs, |(pattern, replacement), text| {
            Ok(pcre::preg_replace(pattern, replacement, text, limit, &mut names::warn)
                .ok()
                .map(|(text, count)| (text.into_owned(), count)))
        })
    })
}

/// Replaces each match of `pattern` in `subject` by what `callback` answers of it.
fn replaced_by(
    function: &str,
    pattern: &[u8],
    callback: &Mixed,
    subject: &[u8],
    limit: i64,
    flags: i64,
) -> Result<Option<Replaced>, Thrown> {
    let groups = if flags & UNMATCHED_AS_NULL != 0 { pcre::preg_groups(pattern).len() } else { 0 };
    let mut thrown = None;
    let answer = pcre::preg_replace_callback(pattern, subject, limit, (function, &mut names::warn), &mut |matched| {
        let set = one_set(&matched, subject, groups, flags);
        match call(callback, vec![Mixed::Array(set)]) {
            Ok(replacement) => Some(bytes(&replacement)),
            Err(error) => {
                thrown = Some(error);

                None
            }
        }
    });

    thrown.map_or_else(|| Ok(answer.ok().flatten()), Err)
}

fn preg_replace_callback(arguments: &mut [Mixed]) -> Given {
    let patterns = patterns(at(arguments, 0));
    let callback = at(arguments, 1).clone();
    let limit = replacements_allowed(arguments, 3);
    let flags = arguments.get(5).map_or(0, int);

    in_subjects(arguments, (2, 4), |subject| {
        replaced_in_turn(subject, &patterns, |pattern, text| {
            replaced_by("preg_replace_callback", pattern, &callback, text, limit, flags)
        })
    })
}

fn preg_replace_callback_array(arguments: &mut [Mixed]) -> Given {
    let mut pairs = Vec::new();
    for (key, callback) in array_of(at(arguments, 0))?.iter() {
        if matches!(key, Key::Word(_)) {
            let why = "preg_replace_callback_array(): Argument #1 ($pattern) must contain only string patterns as keys";

            return Err((b"TypeError", why.to_owned()));
        }
        pairs.push((bytes(&key_value(&key)), callback));
    }
    let limit = replacements_allowed(arguments, 2);
    let flags = arguments.get(4).map_or(0, int);

    in_subjects(arguments, (1, 3), |subject| {
        replaced_in_turn(subject, &pairs, |(pattern, callback), text| {
            replaced_by("preg_replace_callback_array", pattern, callback, text, limit, flags)
        })
    })
}

/// Moves an array's internal pointer, and gives the value it then stands at, or false.
fn moved(a: &mut [Mixed], function: &str, motion: fn(&mut Array)) -> Given {
    let Some(Mixed::Array(array)) = a.first_mut() else {
        return Err((b"Error".as_slice(), format!("{function}() of an object is not answered yet")));
    };
    motion(array);

    Ok(array.current().map_or(Mixed::Bool(false), |(_, value)| value))
}
