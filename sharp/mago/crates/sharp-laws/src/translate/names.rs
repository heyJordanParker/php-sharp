//! PHP# names as the law checker writes them.

/// Names the checker declares for every class-like, which `«»` does not free.
pub(crate) const RESERVED: &[&str] = &["rec", "casesOn", "recOn", "noConfusion", "noConfusionType", "below", "brecOn"];

/// One PHP# identifier: in `«»`, which keeps the name whatever it is, so no PHP# name is one of the solver's words.
pub(crate) fn identifier(name: &[u8]) -> String {
    format!("«{}»", String::from_utf8_lossy(name))
}

/// A fully qualified PHP name, `App\Shared\Money`, as its name here, `«App».«Shared».«Money»`.
pub(crate) fn full_name(name: &[u8]) -> String {
    let name = name.strip_prefix(b"\\").unwrap_or(name);

    name.split(|byte| *byte == b'\\').map(identifier).collect::<Vec<_>>().join(".")
}

/// The member `member` of the class whose name is `class`.
pub(crate) fn member(class: &str, member: &[u8]) -> String {
    format!("{class}.{}", identifier(member))
}

/// The default of the parameter at `position` of the method whose name is `method`, which a call that leaves its
/// argument out passes: `«App».«Shop».«Order».«ship».«$default1»`.
pub(crate) fn default(method: &str, position: usize) -> String {
    format!("{method}.«$default{position}»")
}

/// A name as PHP# reads it, without the `«»` it is written in: `App.Shared.Money.add` of
/// `«App».«Shared».«Money».«add»`.
pub(crate) fn unescaped(name: &str) -> String {
    name.replace(['«', '»'], "")
}

/// The last segment of a fully qualified PHP name: `Money` of `App\Shared\Money`.
pub(crate) fn short_name(name: &[u8]) -> String {
    String::from_utf8_lossy(name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name)).into_owned()
}

/// A PHP# string as the solver's text of its bytes.
pub(crate) fn string(bytes: &[u8]) -> String {
    let written: String = bytes
        .iter()
        .map(|&byte| match byte {
            b'"' => "\"\"".to_owned(),
            b'\\' => "\\u{5c}".to_owned(),
            b' '..=b'~' => char::from(byte).to_string(),
            byte => format!("\\u{{{byte:x}}}"),
        })
        .collect();

    format!("\"{written}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_is_escaped_whatever_it_is_and_reads_back_unescaped() {
        assert_eq!(identifier(b"until"), "«until»");
        assert_eq!(identifier(b"currency"), "«currency»");
        assert_eq!(full_name(br"\App\Shared\Money"), "«App».«Shared».«Money»");
        assert_eq!(member("«App».«Range»", b"end"), "«App».«Range».«end»");
        assert_eq!(unescaped(&member("«App».«Range»", b"end")), "App.Range.end");
    }

    #[test]
    fn a_string_is_its_bytes() {
        assert_eq!(string(b"EUR"), "\"EUR\"");
        assert_eq!(string(b""), "\"\"");
        assert_eq!(string(b"a\"b\\u{41}"), "\"a\"\"b\\u{5c}u{41}\"");
        assert_eq!(string("\u{e9}".as_bytes()), "\"\\u{c3}\\u{a9}\"");
    }
}
