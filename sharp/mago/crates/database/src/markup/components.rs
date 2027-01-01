//! What a view's tags say of the components they name, which another file each declares: which attributes are its
//! parameters, and whether it hands the others on to an element of its own.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::find;
use super::is_name_part;
use super::member_end;
use super::split_default;

/// The components a view shows, by the name of each one's tag. One whose file isn't there is missing.
#[derive(Debug, Default, Clone)]
pub struct Components(HashMap<String, Taken>);

#[derive(Debug, Clone)]
struct Taken {
    parameters: HashSet<String>,
    /// An element of the component has `@attributes`.
    hands_on: bool,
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

        let is_own = taken.parameters.contains(attribute);

        !is_own && (!taken.is_package || !attribute.starts_with('@'))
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

/// The names of the view's `[Parameter]` properties.
fn parameters(source: &[u8]) -> HashSet<String> {
    let mut names = HashSet::default();
    let mut from = 0;
    while let Some(at) = find(source, from, b"[Parameter]") {
        let start = at + b"[Parameter]".len();
        from = member_end(source, start, source.len()).max(start);
        let (end, _) = split_default(source, start, from);
        let declared = &source[start..end];
        let declared = declared.iter().rposition(|byte| *byte == b'{').map_or(declared, |open| &declared[..open]);
        let declared = declared.trim_ascii_end();
        let begin = declared.iter().rposition(|byte| !is_name_part(*byte)).map_or(0, |before| before + 1);
        names.insert(String::from_utf8_lossy(&declared[begin..]).into_owned());
    }

    names
}
