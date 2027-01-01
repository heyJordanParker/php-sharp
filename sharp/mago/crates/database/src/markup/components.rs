//! What a view's tags say of the components they name, which another file each declares: which attributes are its
//! parameters, and whether it hands the others on to an element of its own.

use mago_hash::HashMap;

use super::escape;
use super::find;
use super::is_name_part;
use super::member_end;
use super::split_default;

/// The components a view shows, by the name of each one's tag. One whose file isn't there is missing.
#[derive(Debug, Default, Clone)]
pub struct Components(HashMap<String, Taken>);

#[derive(Debug, Clone)]
struct Taken {
    /// The type of each parameter, by its name.
    parameters: HashMap<String, String>,
    /// An element of the component has `@attributes`.
    hands_on: bool,
    /// It shows what stands between its tags, and states nothing to show where a tag has nothing there.
    needs_content: bool,
    /// It is a component of a package from npm, which hears events as its own props say.
    is_package: bool,
    /// An element of the component has a `name` of its own, as an input of a form has.
    names_fields: bool,
}

impl Components {
    /// The components of the view `source`, which stands in `namespace`. `read` gives the view of a
    /// class by its name, and whether a package from npm declares it.
    pub fn of(source: &[u8], namespace: Option<&str>, read: impl Fn(&str) -> Option<(Vec<u8>, bool)>) -> Self {
        let mut names: HashMap<String, String> = HashMap::default();
        for line in source.split(|byte| *byte == b'\n') {
            if let Some(import) = line.trim_ascii_start().strip_prefix(b"@import ") {
                let import = import.trim_ascii();
                let import = String::from_utf8_lossy(import.strip_suffix(b";").unwrap_or(import)).into_owned();
                let name = import.rsplit('.').next().unwrap_or_default().to_owned();
                names.insert(name, import);
            }
        }
        let mut held = HashMap::default();
        let mut from = 0;
        while let Some(at) = find(source, from, b"<") {
            from = at + 1;
            let length = source[from..].iter().take_while(|byte| is_name_part(**byte)).count();
            if length == 0 || !source[from].is_ascii_uppercase() {
                continue;
            }
            let tag = String::from_utf8_lossy(&source[from..from + length]).into_owned();
            if held.contains_key(&tag) {
                continue;
            }
            let class = names.get(&tag).cloned().unwrap_or_else(|| match namespace {
                Some(namespace) if !namespace.is_empty() => format!("{namespace}.{tag}"),
                _ => tag.clone(),
            });
            if let Some((view, is_package)) = read(&class) {
                held.insert(
                    tag,
                    Taken {
                        parameters: parameters(&view),
                        needs_content: needs_content(&view),
                        hands_on: takes_attributes(&view),
                        is_package,
                        names_fields: find(&view, 0, b" name=").is_some(),
                    },
                );
            }
        }

        Self(held)
    }

    /// Whether the component hands the attribute on, which is none of its parameters.
    pub(super) fn hands_on(&self, tag: &str, attribute: &str) -> bool {
        let Some(taken) = self.0.get(tag).filter(|taken| taken.hands_on) else {
            return false;
        };

        let is_own = taken.parameters.contains_key(attribute);

        !is_own && (!taken.is_package || !attribute.starts_with('@'))
    }

    /// The value of PHP# that the text written for a parameter is: a number or a link, where the parameter takes one.
    pub(super) fn literal(&self, tag: &str, attribute: &str, text: &str) -> Option<String> {
        let kind = self.0.get(tag)?.parameters.get(attribute)?;
        match kind.trim_end_matches('?') {
            "int" => text.parse::<i64>().is_ok().then(|| text.to_owned()),
            "float" => {
                let plain = text.bytes().all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'-'));

                (plain && text.parse::<f64>().is_ok())
                    .then(|| if text.contains('.') { text.to_owned() } else { format!("{text}.0") })
            }
            "Url" => link(text),
            _ => None,
        }
    }

    /// Whether each tag of the component gives it content, which an element with nothing in it gives as nothing.
    pub(super) fn needs_content(&self, tag: &str) -> bool {
        self.0.get(tag).is_some_and(|taken| taken.needs_content)
    }

    /// Whether the component is one of a package from npm.
    pub(super) fn is_package(&self, tag: &str) -> bool {
        self.0.get(tag).is_some_and(|taken| taken.is_package)
    }

    /// Whether the tag may stand for inputs of a form that its own file names.
    pub(super) fn names_fields(&self, tag: &str) -> bool {
        self.0.get(tag).is_some_and(|taken| taken.names_fields)
    }

    /// Whether the view of the component was read, and hands nothing on.
    pub(super) fn keeps(&self, tag: &str) -> bool {
        self.0.get(tag).is_some_and(|taken| !taken.hands_on)
    }
}

/// The first line of a page that runs in the browser.
pub(super) const RENDER_MODE: &[u8] = b"@rendermode InteractiveWebAssembly";

/// Whether the view is a page that runs in the browser, as its first line says. Only comments stand before that line.
#[must_use]
pub fn runs_in_browser(source: &[u8]) -> bool {
    let mut rest = source.trim_ascii_start();
    while rest.starts_with(b"@*")
        && let Some(end) = find(rest, 2, b"*@")
    {
        rest = rest[end + 2..].trim_ascii_start();
    }

    rest.strip_prefix(RENDER_MODE).is_some_and(|after| after.first().is_none_or(|next| next.is_ascii_whitespace()))
}

/// Where the name of the first event stands that a tag of the view calls a function for, as `@onclick`.
#[must_use]
pub fn first_event(source: &[u8]) -> Option<std::ops::Range<usize>> {
    let mut from = 0;
    while let Some(at) = find(source, from, b"@on") {
        from = at + b"@on".len();
        let end = from + source[from..].iter().take_while(|byte| byte.is_ascii_lowercase()).count();
        let follows = at.checked_sub(1).is_some_and(|before| source[before].is_ascii_whitespace());
        if follows && end > from && source.get(end) == Some(&b'=') {
            return Some(at..end);
        }
    }

    None
}

/// Whether an element of the view has `@attributes`.
pub(super) fn takes_attributes(source: &[u8]) -> bool {
    let mut from = 0;
    while let Some(at) = find(source, from, b"@attributes") {
        from = at + b"@attributes".len();
        if !source.get(from).is_some_and(|byte| is_name_part(*byte)) {
            return true;
        }
    }

    false
}

/// The `Url` of PHP# for an address on this site, as `/orders?page=2`, or a whole one, as `https://example.com/help`.
fn link(text: &str) -> Option<String> {
    let (rest, fragment) = text.split_once('#').map_or((text, None), |(rest, fragment)| (rest, Some(fragment)));
    let (rest, query) = rest.split_once('?').map_or((rest, None), |(rest, query)| (rest, Some(query)));
    let (scheme, host, path) = match rest.split_once("://") {
        Some((scheme @ ("http" | "https"), rest)) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));

            (scheme, host, path)
        }
        _ if !rest.contains(':') => ("", "", rest),
        _ => return None,
    };
    if host.contains([':', '@']) {
        return None;
    }
    let written = |text: &str| format!("\"{}\"", escape(text.as_bytes()));
    let part =
        |name: &str, held: Option<&str>| held.map_or(String::new(), |held| format!(", {name}: {}", written(held)));

    Some(format!(
        "new Url({}, {}, path: {}{}{})",
        written(scheme),
        written(host),
        written(path),
        part("query", query),
        part("fragment", fragment)
    ))
}

/// Whether the view has a `content` parameter with no default.
fn needs_content(source: &[u8]) -> bool {
    let Some(at) = find(source, 0, b" Html content {") else {
        return false;
    };
    let end = source[at..].iter().position(|byte| *byte == b'\n').map_or(source.len(), |length| at + length);

    !source[at..end].contains(&b'=')
}

/// The type of each of the view's `[Parameter]` properties, by its name.
fn parameters(source: &[u8]) -> HashMap<String, String> {
    let mut names = HashMap::default();
    let mut from = 0;
    while let Some(at) = find(source, from, b"[Parameter]") {
        let start = at + b"[Parameter]".len();
        from = member_end(source, start, source.len()).max(start);
        let (end, _) = split_default(source, start, from);
        let declared = &source[start..end];
        let declared = declared.iter().rposition(|byte| *byte == b'{').map_or(declared, |open| &declared[..open]);
        let declared = declared.trim_ascii_end();
        let begin = declared.iter().rposition(|byte| !is_name_part(*byte)).map_or(0, |before| before + 1);
        let before = declared[..begin].trim_ascii_end();
        let before = before.strip_suffix(b"@").unwrap_or(before).trim_ascii_end();
        let kind = before.iter().rposition(u8::is_ascii_whitespace).map_or(before, |space| &before[space + 1..]);
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        names.insert(text(&declared[begin..]), text(kind));
    }

    names
}
