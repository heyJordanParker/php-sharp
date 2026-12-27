//! The rows of the functions of stream filters.

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::given;
use super::int;
use super::streamed;
use crate::mixed::Mixed;
use crate::names;
use crate::resource::Resource;
use crate::stream_filters;
use crate::value::Text;

/// PHP's `STREAM_FILTER_READ` and `STREAM_FILTER_WRITE`.
const READ: i64 = 1;
const WRITE: i64 = 2;

pub(super) const STREAM_FILTERS: &[(&str, Function)] = &[
    ("stream_filter_register(string $filter_name, string $class)", |a| {
        Ok(Mixed::Bool(stream_filters::register(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("stream_filter_append($stream, string $filter_name, int $mode=, mixed $params=)", |a| {
        attached(a, "stream_filter_append", false)
    }),
    ("stream_filter_prepend($stream, string $filter_name, int $mode=, mixed $params=)", |a| {
        attached(a, "stream_filter_prepend", true)
    }),
    ("stream_filter_remove($stream_filter)", |a| {
        let found = match at(a, 0) {
            Mixed::Resource(filter) => filter.filtering().map(|held| (filter, held)),
            _ => None,
        };
        let Some((filter, (stream, Mixed::Object(object)))) = found else {
            let why = "stream_filter_remove(): Argument #1 ($stream_filter) must be an open stream filter resource";

            return Err((b"TypeError", why.to_owned()));
        };
        let filters = stream.with(|open| open.filters.clone()).unwrap_or_default();
        if let Some(at) = filters.iter().position(|held| stream_filters::same(held, &object)) {
            // What it holds back comes out through the filters after it, and is written.
            if let Some(last) = stream_filters::through(&filters[at..=at], Vec::new(), true, "stream_filter_remove")
                && let Some(last) = stream_filters::through(&filters[at + 1..], last, false, "stream_filter_remove")
                && !last.is_empty()
            {
                stream.with(|open| open.write_all(&last));
            }
            stream.with(|open| open.filters.retain(|held| !stream_filters::same(held, &object)));
            stream_filters::closed(&filters[at..=at]);
        }
        filter.close();

        Ok(Mixed::Bool(true))
    }),
    ("stream_bucket_new($stream, string $buffer)", |a| Ok(stream_filters::bucket(&bytes(at(a, 1))))),
    ("stream_bucket_make_writeable($brigade)", |a| {
        let taken = match at(a, 0) {
            Mixed::Resource(brigade) => brigade.with_brigade(std::collections::VecDeque::pop_front),
            _ => None,
        };

        Ok(taken.flatten().unwrap_or(Mixed::Null))
    }),
    ("stream_bucket_append($brigade, object $bucket)", |a| put(a, "stream_bucket_append", false)),
    ("stream_bucket_prepend($brigade, object $bucket)", |a| put(a, "stream_bucket_prepend", true)),
];

fn put(a: &[Mixed], function: &str, first: bool) -> Given {
    let bucket = at(a, 1).clone();
    let put = match at(a, 0) {
        Mixed::Resource(brigade) => brigade.with_brigade(|buckets| {
            if first {
                buckets.push_front(bucket);
            } else {
                buckets.push_back(bucket);
            }
        }),
        _ => None,
    };
    let why = || format!("{function}(): Argument #1 ($brigade) must be a bucket brigade");

    put.map(|()| Mixed::Null).ok_or_else(|| (b"TypeError".as_slice(), why()))
}

fn attached(a: &[Mixed], function: &str, first: bool) -> Given {
    let reads = streamed(a, function, |open| open.reads())?;
    let which = given(a, 2).map_or(0, int);
    // A read passes through no filter yet, so none is attached to one that it would skip.
    if which & READ != 0 || (which == 0 && reads) {
        return Err((b"Error", format!("{function}() of a filter for reading is not answered yet")));
    }
    let Mixed::Resource(stream) = at(a, 0) else {
        return Ok(Mixed::Bool(false));
    };
    let name = bytes(at(a, 1));
    let params = given(a, 3).cloned().unwrap_or_else(|| Mixed::String(Text::new(Vec::new())));
    let Some(made) = stream_filters::filter(&name, params, stream) else {
        let name = String::from_utf8_lossy(&name);
        names::warn(&format!("{function}(): Unable to create or locate filter \"{name}\""));

        return Ok(Mixed::Bool(false));
    };
    if which == 0 || which & WRITE != 0 {
        stream.with(|open| {
            let at = if first { 0 } else { open.filters.len() };
            open.filters.insert(at, made.clone());
        });
    }

    Ok(Mixed::Resource(Resource::filter(stream.clone(), made)))
}
