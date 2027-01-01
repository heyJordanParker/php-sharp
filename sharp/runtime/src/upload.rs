//! main/rfc1867.c and the form reader of main/php_content_types.c.
//!
//! They give the fields and the uploaded files of a request's body, as PHP reads `$_POST` and `$_FILES`. A file lasts
//! until the request ends, unless the app moved it.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use memchr::memchr;
use memchr::memmem;

use crate::file;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::url;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Text;

/// PHP's `max_file_uploads`.
const MOST_FILES: usize = 20;
/// The longest boundary rfc1867.c takes, its buffer of 5 KiB less `\r\n--`.
const LONGEST_BOUNDARY: usize = 5120 - 4;

/// An uploaded file, as `Sharp.Net.FormFile` names it.
pub struct File {
    pub name: Vec<u8>,
    pub file_name: Vec<u8>,
    pub content_type: Vec<u8>,
    pub size: i64,
    pub path: Vec<u8>,
}

/// What the request a thread answers posted.
#[derive(Default)]
pub struct Posted {
    fields: Array,
    /// In the order `$_FILES` lists them.
    files: Vec<File>,
    /// What `$_FILES` starts as, which also has each field no file was chosen for.
    superglobal: Array,
    /// Each temporary file the reading wrote.
    uploaded: Vec<Vec<u8>>,
}

thread_local! {
    /// None for a request that posted no form, as most.
    static POSTED: RefCell<Option<Posted>> = const { RefCell::new(None) };
}

/// What a waiting request takes off its thread.
#[must_use]
pub fn take() -> Option<Posted> {
    POSTED.take()
}

pub fn put(posted: Option<Posted>) {
    POSTED.set(posted);
}

/// What `read` gives of what the request posted, or nothing where it posted no form.
fn posted<T>(read: impl FnOnce(&Posted) -> T) -> T
where
    T: Default,
{
    POSTED.with_borrow(|posted| posted.as_ref().map(read)).unwrap_or_default()
}

/// Reads the body of a `POST` whose `content-type` names a form.
///
/// # Errors
///
/// Gives the status of a request whose upload failed: 400 for one the request caused, and 500 for a file the server
/// couldn't keep.
pub fn read(content_type: &[u8], body: &[u8]) -> Result<(), i32> {
    let end = content_type.iter().position(|byte| b";, ".contains(byte)).unwrap_or(content_type.len());
    let media = &content_type[..end];
    if media.eq_ignore_ascii_case(b"application/x-www-form-urlencoded") {
        let fields = url::post_variables(body, &mut names::warn);
        POSTED.set(Some(Posted { fields, ..Posted::default() }));
    } else if media.eq_ignore_ascii_case(b"multipart/form-data") {
        let mut posted = Posted::default();
        let read = multipart(&mut posted, content_type, body);
        POSTED.set(Some(posted));
        return read;
    }

    Ok(())
}

/// Forgets what the request posted, and deletes the files nothing moved.
pub fn end() {
    for path in POSTED.take().into_iter().flat_map(|posted| posted.uploaded) {
        let _ = std::fs::remove_file(OsStr::from_bytes(&path));
    }
}

/// What `$_POST` starts as.
#[must_use]
pub fn posted_fields() -> Array {
    posted(|posted| posted.fields.clone())
}

/// What `$_FILES` starts as.
#[must_use]
pub fn posted_files() -> Array {
    posted(|posted| posted.superglobal.clone())
}

/// The fields of the form, as compiled code holds a `Map<int|string, Any?>`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_form() -> Keyed {
    let mut map = Keyed::of_mixed();
    posted(|posted| {
        for (key, value) in &posted.fields {
            map.put(key, value.into_slot());
        }
    });

    map
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_file_count() -> i64 {
    posted(|posted| posted.files.len() as i64)
}

/// The field, the file name, the content type or the path of the file at `index`, as `part` is 0 to 3.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_file(index: i64, part: i64) -> Text {
    let bytes = posted(|posted| {
        let file = usize::try_from(index).ok().and_then(|index| posted.files.get(index));
        let bytes = file.map(|file| match part {
            0 => &file.name,
            1 => &file.file_name,
            2 => &file.content_type,
            _ => &file.path,
        });

        bytes.cloned().unwrap_or_default()
    });

    Text::new(bytes)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_file_size(index: i64) -> i64 {
    posted(|posted| usize::try_from(index).ok().and_then(|index| posted.files.get(index)).map_or(0, |file| file.size))
}

/// The next line of `rest`, without its `\n` or `\r\n`, or `None` once no line ends in it.
fn line<'body>(rest: &mut &'body [u8]) -> Option<&'body [u8]> {
    let end = memchr(b'\n', rest)?;
    let line = &rest[..end];
    *rest = &rest[end + 1..];

    Some(line.strip_suffix(b"\r").unwrap_or(line))
}

/// The `Content-Disposition` and the `Content-Type` of the part after the next boundary, the first of each.
fn headers(rest: &mut &[u8], boundary: &[u8]) -> Option<[Option<Vec<u8>>; 2]> {
    loop {
        if line(rest)? == boundary {
            break;
        }
    }
    let mut kept: [Option<Vec<u8>>; 2] = [None, None];
    // The header that a line with no `:` of its own goes on.
    let mut last = None;
    while let Some(line) = line(rest).filter(|line| !line.is_empty()) {
        let colon = if line[0].is_ascii_whitespace() { None } else { memchr(b':', line) };
        let Some(colon) = colon else {
            if let Some(header) = last.and_then(|at: usize| kept[at].as_mut()) {
                header.extend_from_slice(line);
            }
            continue;
        };
        let name = &line[..colon];
        let at = [b"content-disposition".as_slice(), b"content-type"]
            .iter()
            .position(|header| name.eq_ignore_ascii_case(header));
        last = at.filter(|&at| kept[at].is_none());
        if let Some(at) = last {
            kept[at] = Some(line[colon + 1..].trim_ascii_start().to_vec());
        }
    }

    Some(kept)
}

/// The body of a part, and whether a boundary ends it.
fn part<'body>(rest: &mut &'body [u8], next: &[u8]) -> (&'body [u8], bool) {
    let found = memmem::find(rest, next);
    // A body cut short may end in the start of a boundary, which is no part of the data.
    let at = found.or_else(|| {
        (1..next.len().min(rest.len() + 1))
            .rev()
            .find(|&length| rest.ends_with(&next[..length]))
            .map(|length| rest.len() - length)
    });
    let data = &rest[..at.unwrap_or(rest.len())];
    let data = if at.is_some() { data.strip_suffix(b"\r").unwrap_or(data) } else { data };
    *rest = &rest[at.unwrap_or(rest.len())..];

    (data, found.is_some())
}

/// `php_ap_getword`: the word before the next `stop` that no quote holds, which `rest` then starts after.
fn word<'line>(rest: &mut &'line [u8], stop: u8) -> &'line [u8] {
    let mut at = 0;
    while at < rest.len() && rest[at] != stop {
        let quote = rest[at];
        at += 1;
        if quote == b'"' || quote == b'\'' {
            while at < rest.len() && rest[at] != quote {
                at += if rest[at] == b'\\' && rest.get(at + 1) == Some(&quote) { 2 } else { 1 };
            }
            at = (at + 1).min(rest.len());
        }
    }
    let word = &rest[..at];
    while rest.get(at) == Some(&stop) {
        at += 1;
    }
    *rest = &rest[at..];

    word
}

/// `php_ap_getword_conf`: a value, which may stand in quotes.
fn value_of(text: &[u8]) -> Vec<u8> {
    let text = text.trim_ascii_start();
    let (text, quote) = match text.first() {
        Some(&quote @ (b'"' | b'\'')) => (&text[1..], Some(quote)),
        _ => (&text[..text.iter().position(u8::is_ascii_whitespace).unwrap_or(text.len())], None),
    };
    let mut value = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() && Some(text[at]) != quote {
        if text[at] == b'\\'
            && let Some(&next) = text.get(at + 1)
            && (next == b'\\' || Some(next) == quote)
        {
            at += 1;
        }
        value.push(text[at]);
        at += 1;
    }

    value
}

/// The boundary a multipart `content-type` names.
fn boundary(content_type: &[u8]) -> Option<&[u8]> {
    let at = memmem::find(content_type, b"boundary")
        .or_else(|| memmem::find(&content_type.to_ascii_lowercase(), b"boundary"))?;
    let rest = &content_type[at..];
    let value = &rest[memchr(b'=', rest)? + 1..];
    let value = match value.strip_prefix(b"\"") {
        Some(quoted) => &quoted[..memchr(b'"', quoted)?],
        None => &value[..value.iter().position(|byte| b",;".contains(byte)).unwrap_or(value.len())],
    };

    (value.len() <= LONGEST_BOUNDARY).then_some(value)
}

/// Whether every `[` of a file field's name is closed, and each `]` ends the name or starts the next key.
fn brackets_close(name: &[u8]) -> bool {
    let mut open = 0i64;
    for (at, &byte) in name.iter().enumerate() {
        if byte == b'[' {
            open += 1;
        } else if byte == b']' {
            open -= 1;
            if name.get(at + 1).is_some_and(|&next| next != b'[') {
                return false;
            }
        }
        if open < 0 {
            return false;
        }
    }

    open == 0
}

/// Puts one posted file in `$_FILES` as PHP does: each of its values under its own key, then what the brackets of the
/// field's name say.
fn list(files: &mut Array, field: &[u8], file_name: &[u8], file: Option<&File>) {
    let (base, rest) = field.split_at(memchr(b'[', field).unwrap_or(field.len()));
    let text = |bytes: &[u8]| Mixed::text(bytes);
    let values = [
        ("name", text(file.map_or(&[][..], |file| &file.file_name))),
        ("full_path", text(file_name)),
        ("type", text(file.map_or(&[][..], |file| &file.content_type))),
        ("tmp_name", text(file.map_or(&[][..], |file| &file.path))),
        // `UPLOAD_ERR_OK`, or `UPLOAD_ERR_NO_FILE`.
        ("error", Mixed::Int(if file.is_some() { 0 } else { 4 })),
        ("size", Mixed::Int(file.map_or(0, |file| file.size))),
    ];
    for (key, value) in values {
        url::register(files, [base, b"[", key.as_bytes(), b"]", rest].concat(), value);
    }
}

/// The bytes of `name` before its first NUL, where PHP's C reads a name to.
fn to_nul(mut name: Vec<u8>) -> Vec<u8> {
    name.truncate(memchr(0, &name).unwrap_or(name.len()));

    name
}

fn multipart(posted: &mut Posted, content_type: &[u8], body: &[u8]) -> Result<(), i32> {
    let Some(boundary) = boundary(content_type) else {
        names::warn("Missing boundary in multipart/form-data POST data");
        return Ok(());
    };
    let first = [b"--".as_slice(), boundary].concat();
    let next = [b"\n--".as_slice(), boundary].concat();
    let mut rest = body;
    let (mut variables, mut opened, mut parts, mut anonymous) = (0, 0, 0, 0u32);
    let mut most_size = 0;
    let mut refusal = Ok(());
    // Where each file stands in `$_FILES`, as the index into `read`.
    let mut listed = Array::new();
    let mut read: Vec<Option<File>> = Vec::new();
    while !rest.is_empty() {
        let Some([disposition, kind]) = headers(&mut rest, &first) else {
            break;
        };
        let Some(disposition) = disposition else {
            continue;
        };
        parts += 1;
        if parts > url::MOST_VARIABLES + MOST_FILES {
            names::warn("Multipart body parts limit exceeded 1020.");
            break;
        }
        let (mut name, mut file_name) = (None, None);
        let mut pairs = disposition.trim_ascii_start();
        while !pairs.is_empty() {
            let mut pair = word(&mut pairs, b';');
            pairs = pairs.trim_ascii_start();
            if pair.contains(&b'=') {
                let key = word(&mut pair, b'=');
                if key.eq_ignore_ascii_case(b"name") {
                    name = Some(to_nul(value_of(pair)));
                } else if key.eq_ignore_ascii_case(b"filename") {
                    file_name = Some(to_nul(value_of(pair)));
                }
            }
        }
        if file_name.is_none()
            && let Some(name) = &name
        {
            let (value, _) = part(&mut rest, &next);
            variables += 1;
            if variables <= url::MOST_VARIABLES {
                url::register(&mut posted.fields, name.clone(), Mixed::text(value));
            } else if variables == url::MOST_VARIABLES + 1 {
                names::warn("Input variables exceeded 1000. To increase the limit change max_input_vars in php.ini.");
            }
            if name.eq_ignore_ascii_case(b"MAX_FILE_SIZE") {
                let digits = value.iter().take_while(|byte| byte.is_ascii_digit()).count();
                most_size = std::str::from_utf8(&value[..digits]).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
            }
            continue;
        }
        if opened >= MOST_FILES {
            if opened == MOST_FILES {
                opened += 1;
                names::warn("Maximum number of allowable file uploads has been exceeded");
            }
            continue;
        }
        let Some(file_name) = file_name else {
            names::warn("File Upload Mime headers garbled");
            break;
        };
        let name = name.unwrap_or_else(|| {
            anonymous += 1;
            (anonymous - 1).to_string().into_bytes()
        });
        if !brackets_close(&name) {
            continue;
        }
        // A field with no file chosen gives none, and takes the place of the one before it.
        if file_name.is_empty() {
            list(&mut posted.superglobal, &name, b"", None);
            url::register(&mut listed, name, Mixed::Null);
            continue;
        }
        let (data, ended) = part(&mut rest, &next);
        opened += 1;
        if most_size != 0 && data.len() > most_size {
            refusal = refusal.and(Err(400));
            continue;
        }
        let Some(path) = file::tempnam(b"", b"php") else {
            names::warn("File upload error - unable to create a temporary file");
            refusal = Err(500);
            continue;
        };
        if std::fs::write(OsStr::from_bytes(&path), data).is_err() {
            let _ = std::fs::remove_file(OsStr::from_bytes(&path));
            refusal = Err(500);
            continue;
        }
        if !ended {
            let _ = std::fs::remove_file(OsStr::from_bytes(&path));
            refusal = refusal.and(Err(400));
            continue;
        }
        posted.uploaded.push(path.clone());
        let base = file_name.rsplit(|&byte| byte == b'/' || byte == b'\\').next().unwrap_or_default();
        let kind = kind.unwrap_or_default();
        let kind = &kind[..memchr(b';', &kind).unwrap_or(kind.len())];
        let file = File {
            name: Vec::new(),
            file_name: base.to_vec(),
            content_type: kind.to_vec(),
            size: data.len() as i64,
            path,
        };
        list(&mut posted.superglobal, &name, &file_name, Some(&file));
        url::register(&mut listed, name, Mixed::Int(read.len() as i64));
        read.push(Some(file));
    }
    // A field with a number for its name is one PHP# leaves out, as php-http does.
    for (key, value) in &listed {
        if let Key::Text(field) = key {
            walk(&field, &value, &mut read, &mut posted.files);
        }
    }

    refusal
}

/// Adds the files under `value`, each posted by `field`.
fn walk(field: &[u8], value: &Mixed, read: &mut [Option<File>], files: &mut Vec<File>) {
    match value {
        Mixed::Array(entries) => {
            for (_, value) in entries {
                walk(field, &value, read, files);
            }
        }
        Mixed::Int(at) => {
            if let Some(mut file) = usize::try_from(*at).ok().and_then(|at| read.get_mut(at)).and_then(Option::take) {
                file.name = field.to_vec();
                files.push(file);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: &[u8] = b"multipart/form-data; boundary=\"x\"";

    #[test]
    fn a_form_holds_each_files_bytes_until_the_request_ends() {
        let body = b"--x\r\nContent-Disposition: form-data; name=\"a.b[]\"\r\n\r\none\r\n\
            --x\r\nContent-Disposition: form-data; name=\"f\"; filename=\"c:\\d\\note.txt\"\r\n\
            Content-Type: text/plain; charset=utf-8\r\n\r\nsec\r\nond\r\n--x--\r\n";

        assert_eq!(read(KIND, body), Ok(()));
        let path = posted(|posted| {
            let fields: Vec<_> = (&posted.fields).into_iter().map(|(key, _)| key).collect();
            assert_eq!(fields, [Key::Text(Text::new(b"a_b".to_vec()))]);
            let [file] = posted.files.as_slice() else { panic!("one file") };
            assert_eq!((file.name.as_slice(), file.file_name.as_slice()), (&b"f"[..], &b"note.txt"[..]));
            assert_eq!((file.content_type.as_slice(), file.size), (&b"text/plain"[..], 8));

            file.path.clone()
        });
        assert_eq!(std::fs::read(OsStr::from_bytes(&path)).ok().as_deref(), Some(&b"sec\r\nond"[..]));
        end();
        assert!(!std::path::Path::new(OsStr::from_bytes(&path)).exists());
    }

    #[test]
    fn a_file_cut_short_refuses_the_request() {
        let body = b"--x\r\nContent-Disposition: form-data; name=f; filename=a\r\n\r\nhalf";

        assert_eq!(read(KIND, body), Err(400));
        end();
    }
}
