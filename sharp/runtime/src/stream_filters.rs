//! main/streams/userspace.c: the filters a program writes in a class that extends `php_user_filter`, which the bytes
//! of a stream pass through in buckets.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::VecDeque;

use crate::classes::std_class;
use crate::mixed::Mixed;
use crate::names;
use crate::resource::Resource;
use crate::shared::Shared;
use crate::stream;
use crate::throw;
use crate::value::Reference;
use crate::value::Text;

/// What `filter` answers to pass its output on, and to ask for more first.
const PASS_ON: i64 = 2;
const FEED_ME: i64 = 1;

thread_local! {
    /// The class of each filter the program registered, by the name it registered.
    static REGISTERED: RefCell<HashMap<Vec<u8>, Vec<u8>>> = RefCell::new(HashMap::new());
}

/// PHP's `stream_filter_register`, false where the name is taken.
#[must_use]
pub fn register(name: &[u8], class: &[u8]) -> bool {
    REGISTERED.with_borrow_mut(|registered| {
        let free = !registered.contains_key(name);
        if free {
            registered.insert(name.to_vec(), class.to_vec());
        }

        free
    })
}

/// The class of the filter of the name, or of the wildcard it is registered under, as `name.*` takes `name.of`.
fn class_of(name: &[u8]) -> Option<Vec<u8>> {
    REGISTERED.with_borrow(|registered| {
        let mut found = registered.get(name);
        let mut rest = name;
        while found.is_none() {
            let Some(at) = rest.iter().rposition(|&byte| byte == b'.') else {
                break;
            };
            rest = &rest[..at];
            found = registered.get(&[rest, b".*"].concat());
        }

        found.cloned()
    })
}

/// A new object of the filter's class, told its name, its parameters and its stream. None where no class answers for
/// the name, or its `onCreate` refuses.
#[must_use]
pub fn filter(name: &[u8], params: Mixed, stream: &Resource) -> Option<Mixed> {
    let class = class_of(name)?;
    if !names::knows(&class) {
        return None;
    }
    // SAFETY: a call gives one holder of its result.
    let made = unsafe { names::new(&class, &[]).take() };
    if throw::throwing() {
        return None;
    }
    let set = |property: &[u8], value| std_class::set_property(&made, &Text::new(property.to_vec()), value);
    set(b"filtername", Mixed::String(Text::new(name.to_vec())));
    set(b"params", params);
    set(b"stream", Mixed::Resource(stream.clone()));
    let created = names::invoke_method(b"onCreate", vec![made.clone()], b"");

    (!throw::throwing() && !matches!(created, Mixed::Bool(false))).then_some(made)
}

/// A new `StreamBucket` of the bytes.
#[must_use]
pub fn bucket(data: &[u8]) -> Mixed {
    // SAFETY: a call gives one holder of its result.
    let made = unsafe { names::new(b"StreamBucket", &[]).take() };
    let set = |property: &[u8], value| std_class::set_property(&made, &Text::new(property.to_vec()), value);
    set(b"data", Mixed::String(Text::new(data.to_vec())));
    set(b"datalen", Mixed::Int(i64::try_from(data.len()).unwrap_or(i64::MAX)));

    made
}

fn data_of(bucket: &Mixed) -> Vec<u8> {
    let Mixed::Object(object) = bucket else {
        return Vec::new();
    };
    match names::property_value(object, b"data") {
        Some(Mixed::String(data)) => data.to_vec(),
        _ => Vec::new(),
    }
}

/// What the filter gives of the bytes, or why it gave none, which `function` says in PHP's warning.
fn run(filter: &Mixed, data: Vec<u8>, closing: bool, function: &str) -> Option<Vec<u8>> {
    let input = VecDeque::from(if data.is_empty() { Vec::new() } else { vec![bucket(&data)] });
    let (input, output) = (Resource::brigade(input), Resource::brigade(VecDeque::new()));
    let passed = vec![
        filter.clone(),
        Mixed::Resource(input.clone()),
        Mixed::Resource(output.clone()),
        // `$consumed`, which every filter takes by reference.
        Shared::new(Mixed::Null).into_value(),
        Mixed::Bool(closing),
    ];
    // A warning after it is still reported where the program called.
    let given = names::keeping_site(|| names::invoke_method(b"filter", passed, b""));
    if throw::throwing() {
        return None;
    }
    if input.with_brigade(|left| !left.is_empty()).unwrap_or(false) {
        names::warn(&format!("{function}(): Unprocessed filter buckets remaining on input brigade"));
    }
    match given {
        Mixed::Int(PASS_ON) => {
            let buckets = output.with_brigade(std::mem::take).unwrap_or_default();

            Some(buckets.iter().flat_map(data_of).collect())
        }
        Mixed::Int(FEED_ME) => Some(Vec::new()),
        _ => None,
    }
}

/// The bytes after each filter in turn.
#[must_use]
pub fn through(filters: &[Mixed], data: Vec<u8>, closing: bool, function: &str) -> Option<Vec<u8>> {
    filters.iter().try_fold(data, |data, filter| run(filter, data, closing, function))
}

/// Tells each filter its stream is closed.
pub fn closed(filters: &[Mixed]) {
    for filter in filters {
        let _ = names::keeping_site(|| names::invoke_method(b"onClose", vec![filter.clone()], b""));
    }
}

/// Whether both are one filter.
pub(crate) fn same(one: &Mixed, other: &Reference) -> bool {
    matches!(one, Mixed::Object(one) if one.same(other))
}

/// The bytes `php://filter/read=a|b/resource=path` reads, or `None` where the file or a filter fails.
#[must_use]
pub fn read_url(url: &[u8], function: &str) -> Option<Vec<u8>> {
    let spec = url.strip_prefix(b"php://filter/")?;
    let at = spec.windows(10).position(|part| part == b"/resource=")?;
    let (chain, path) = (&spec[..at], &spec[at + 10..]);
    let opened = stream::fopen(path, b"rb", &mut names::warn)?;
    let stream = Resource::new(opened);
    let mut filters = Vec::new();
    for part in chain.split(|&byte| byte == b'/') {
        let names_of = part.strip_prefix(b"read=").unwrap_or(part);
        for name in names_of.split(|&byte| byte == b'|').filter(|name| !name.is_empty()) {
            match filter(name, Mixed::String(Text::new(Vec::new())), &stream) {
                Some(made) => filters.push(made),
                None => {
                    let name = String::from_utf8_lossy(name);
                    names::warn(&format!("{function}(): Unable to create or locate filter \"{name}\""));
                }
            }
        }
    }
    let mut read = Vec::new();
    loop {
        let chunk = stream.with(stream::Stream::read_chunk).unwrap_or_default();
        let ended = chunk.is_empty();
        read.extend(through(&filters, chunk, ended, function)?);
        if ended {
            break;
        }
    }
    closed(&filters);
    stream.close();

    Some(read)
}
