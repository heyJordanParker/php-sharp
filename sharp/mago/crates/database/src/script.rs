//! What an app takes from JavaScript: the npm packages `sharp.toml` lists, and the app's own components in React,
//! Svelte or another framework, whose files stand beside its views.
//!
//! An import names both as it names a class: `ReactDayPicker.DayPicker` is the export `DayPicker` of
//! `react-day-picker`, and `App.Orders.WeekChart` is the component of `app/Orders/WeekChart.tsx`. For each use `sharp`
//! writes a class that takes what the use gives, as the package's types say, so the checker checks it as any call.

use crate::markup::is_name_part;
use crate::remote::is_remote;

/// The endings of a file of the app that holds JavaScript.
pub const ENDINGS: [&str; 6] = [".tsx", ".jsx", ".svelte", ".vue", ".ts", ".js"];

/// Where the classes `sharp` writes for what the app uses of JavaScript stand, as the files of the app do.
pub const CLASSES: &str = "app/.packages";

/// Whether the file of the name holds such a class.
#[must_use]
pub fn is_of_a_package(name: &[u8]) -> bool {
    name.strip_prefix(CLASSES.as_bytes()).is_some_and(|rest| rest.starts_with(b"/"))
}

/// What the app's imports can name that is JavaScript.
#[derive(Debug, Default, Clone)]
pub struct Scripts {
    /// The namespace of each package, as an import is compared, and the package.
    packages: Vec<(Vec<u8>, String)>,
    /// The name of each of the app's own files, as an import is compared, and its path from the project.
    files: Vec<(Vec<u8>, String)>,
    /// The classes of the app whose own code calls JavaScript, or calls one that does.
    callers: Vec<String>,
    /// The classes of the app whose methods a page calls on the server.
    remotes: Vec<String>,
}

/// What a tag gives a component under one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Given {
    /// A text the tag writes.
    Text(String),
    /// A name alone.
    Flag,
    /// A value, or a function whose parameters the tag doesn't show.
    Value,
    /// A function of so many parameters, and whether it waits.
    Function(usize, bool),
    /// A member of the view's that the component shows and writes.
    Bound,
    /// Markup.
    Html,
}

/// A use of a component: a tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// What the view imports.
    pub import: String,
    /// The class that draws it.
    pub class: String,
    pub given: Vec<(String, Given)>,
    /// Where the tag stands in the file.
    pub at: usize,
}

/// The members of an import that a file uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Called {
    pub import: String,
    pub members: Vec<Member>,
}

/// A member of an import, with the place of its first use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub at: usize,
    /// The fewest and the most values it is called with, or none where it is only read.
    pub given: Option<(usize, usize)>,
}

/// The namespace of an npm package: `ReactDayPicker` of `react-day-picker`, and `Stripe.StripeJs` of
/// `@stripe/stripe-js`.
#[must_use]
pub fn namespace_of(package: &str) -> String {
    let parts = package.trim_start_matches('@').split('/').map(|part| {
        part.split(|letter: char| !letter.is_ascii_alphanumeric()).map(capitalized).collect::<Vec<_>>().concat()
    });

    parts.collect::<Vec<_>>().join(".")
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();

    letters.next().map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + letters.as_str())
}

/// A name as an import and a file are compared, since `alert-dialog.tsx` is `AlertDialog`.
fn compared(name: &str) -> Vec<u8> {
    let kept = name.bytes().filter(|byte| !matches!(byte, b'-' | b'_'));

    kept.map(|byte| if byte == b'/' { b'.' } else { byte.to_ascii_lowercase() }).collect()
}

impl Scripts {
    /// What a project can import that lists the npm `packages` and holds the `files`, each a path from its folder.
    #[must_use]
    pub fn new<'name>(packages: impl Iterator<Item = &'name str>, files: impl Iterator<Item = String>) -> Self {
        let files = files.filter_map(|file| {
            let ending = ENDINGS.iter().find(|ending| file.ends_with(*ending))?;

            Some((compared(&file[..file.len() - ending.len()]), file))
        });

        Self {
            packages: packages.map(|name| (compared(&namespace_of(name)), name.to_owned())).collect(),
            files: files.collect(),
            callers: Vec::new(),
            remotes: Vec::new(),
        }
    }

    /// As `self`, knowing which of the app's classes call JavaScript and which a page calls on the server, each given
    /// with its name and its source.
    #[must_use]
    pub fn with_callers(&self, classes: &[(String, &[u8])]) -> Self {
        let mut scripts = self.clone();
        scripts.remotes =
            classes.iter().filter(|(_, source)| is_remote(source)).map(|(class, _)| class.clone()).collect();
        if self.is_empty() {
            return scripts;
        }
        loop {
            let found =
                classes.iter().filter(|(class, source)| !scripts.callers.contains(class) && scripts.reached(source));
            let found: Vec<String> = found.map(|(class, _)| class.clone()).collect();
            if found.is_empty() {
                return scripts;
            }
            scripts.callers.extend(found);
        }
    }

    /// Whether a page calls the methods of the class on the server.
    #[must_use]
    pub fn is_remote(&self, class: &[u8]) -> bool {
        self.remotes.iter().any(|remote| remote.as_bytes() == class)
    }

    /// Whether the code of `source` may need JavaScript to run.
    #[must_use]
    pub fn reached(&self, source: &[u8]) -> bool {
        !self.called(source).is_empty()
            || self.callers.iter().any(|class| {
                source.windows(class.len()).enumerate().any(|(at, word)| {
                    word == class.as_bytes()
                        && !source[..at].last().is_some_and(|&before| is_name_part(before))
                        && !source.get(at + class.len()).is_some_and(|&after| is_name_part(after))
                })
            })
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.packages.is_empty() && self.files.is_empty()
    }

    /// Each npm package, with its namespace, and each file, with its name, as [`Self::holds`] compares them.
    pub fn sources(&self) -> impl Iterator<Item = (&[u8], &str)> {
        self.packages.iter().chain(&self.files).map(|(name, source)| (name.as_slice(), source.as_str()))
    }

    /// Whether the import names something of JavaScript's.
    #[must_use]
    pub fn holds(&self, import: &[u8]) -> bool {
        let import = compared(&String::from_utf8_lossy(import));

        self.packages.iter().chain(&self.files).any(|(name, _)| {
            import.strip_prefix(name.as_slice()).is_some_and(|rest| rest.is_empty() || rest.starts_with(b"."))
        })
    }

    /// Whether the whole name is one of the app's own files of JavaScript.
    #[must_use]
    pub fn is_file(&self, name: &str) -> bool {
        let name = compared(name);

        self.files.iter().any(|(file, _)| *file == name)
    }

    /// The members each import of JavaScript in `source` is called by.
    #[must_use]
    pub fn called(&self, source: &[u8]) -> Vec<Called> {
        if self.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for (at, _) in source.windows(7).enumerate().filter(|(_, word)| *word == b"import ") {
            let start = at + 7;
            let Some(end) = source[start..].iter().position(|&byte| byte == b';').map(|end| start + end) else {
                continue;
            };
            let written = String::from_utf8_lossy(source[start..end].trim_ascii()).into_owned();
            if !self.holds(written.as_bytes()) {
                continue;
            }
            let mut members: Vec<Member> = Vec::new();
            for (name, at) in members_of(source, short(&written).as_bytes()) {
                if at < end || of_an_import(source, at) {
                    continue;
                }
                let given = given_at(&source[at + name.len()..]);
                match members.iter_mut().find(|held| held.name == name) {
                    Some(held) => {
                        held.given = match (held.given, given) {
                            (Some((least, most)), Some(count)) => Some((least.min(count), most.max(count))),
                            (held, given) => held.or(given.map(|count| (count, count))),
                        };
                    }
                    None => members.push(Member { name, at, given: given.map(|count| (count, count)) }),
                }
            }
            if !members.is_empty() {
                found.push(Called { import: written, members });
            }
        }

        found
    }
}

/// The last name of an import.
#[must_use]
pub fn short(import: &str) -> &str {
    import.rsplit('.').next().unwrap_or(import)
}

/// How many values the call gives whose text goes on with `rest` after its name, or none where it is no call.
fn given_at(rest: &[u8]) -> Option<usize> {
    let listed = if rest.starts_with(b"<") { &rest[counted(rest)?.1..] } else { rest };

    listed.starts_with(b"(").then(|| counted(listed).map(|(count, _)| count)).flatten()
}

/// Whether the place in the source is in a line that imports a name.
pub(crate) fn of_an_import(source: &[u8], place: usize) -> bool {
    let start = source[..place].iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
    let line = source[start..place].trim_ascii_start();

    line.strip_prefix(b"@").unwrap_or(line).starts_with(b"import ")
}

/// Each name written after `name.` in the source, with its place.
fn members_of(source: &[u8], name: &[u8]) -> Vec<(String, usize)> {
    let part = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$';
    let whole = [name, b"."].concat();
    let places = source.windows(whole.len()).enumerate().filter(|(at, word)| {
        // A tag's name is no call.
        *word == whole
            && !source[..*at].ends_with(b"<")
            && !source[..*at].ends_with(b"</")
            && !at.checked_sub(1).is_some_and(|before| part(source[before]) || source[before] == b'.')
    });

    places
        .filter_map(|(at, _)| {
            let start = at + whole.len();
            let member: Vec<u8> = source[start..].iter().copied().take_while(|byte| part(*byte)).collect();

            (!member.is_empty()).then(|| (String::from_utf8_lossy(&member).into_owned(), start))
        })
        .collect()
}

/// The name of the class that draws the component `name` where a tag gives it `given`.
#[must_use]
pub fn class_of(name: &str, given: &[(String, Given)]) -> String {
    let mut written = String::new();
    for (name, given) in given {
        let kind = match given {
            Given::Text(_) => "t".to_owned(),
            Given::Flag => "b".to_owned(),
            Given::Value => "v".to_owned(),
            Given::Function(count, waits) => format!("{}{count}", if *waits { "a" } else { "f" }),
            Given::Bound => "m".to_owned(),
            Given::Html => "h".to_owned(),
        };
        written.push_str(&format!("{name}:{kind};"));
    }

    let hash = xxhash_rust::xxh3::xxh3_64(written.as_bytes());
    let letters: String = (0..8).map(|at| char::from(b'a' + (hash >> (at * 4) & 15) as u8)).collect();

    format!("{name}Of{letters}")
}

/// How many parameters the function written as `value` takes and whether it waits, where it shows: a lambda's own, and a method's of the
/// view, whose members are `code`.
#[must_use]
pub fn parameters(value: &[u8], code: &[u8]) -> Option<(usize, bool)> {
    let value = value.trim_ascii();
    let waits = value.starts_with(b"async ");
    let value = value.strip_prefix(b"async ").unwrap_or(value).trim_ascii_start();
    if let Some(method) = value.strip_prefix(b"this.") {
        if !method.iter().all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_') {
            return None;
        }
        // A method's name follows a space, and its list of parameters follows that.
        let declared = [b" ", method, b"("].concat();
        let at = code.windows(declared.len()).position(|word| word == declared)?;

        let start = code[..at].iter().rposition(|byte| matches!(byte, b';' | b'}' | b'{')).map_or(0, |end| end + 1);
        let waits = code[start..at].windows(6).any(|word| word == b"async ");

        return counted(&code[at + declared.len() - 1..]).map(|(count, _)| (count, waits));
    }
    if value.starts_with(b"(") {
        let (count, end) = counted(value)?;

        return value[end..].trim_ascii_start().starts_with(b"=>").then_some((count, waits));
    }
    let name = value.iter().take_while(|byte| byte.is_ascii_alphanumeric() || **byte == b'_').count();

    (name > 0 && value[name..].trim_ascii_start().starts_with(b"=>")).then_some((1, waits))
}

/// How many things the list in parentheses that `text` starts with holds, and where it ends.
fn counted(text: &[u8]) -> Option<(usize, usize)> {
    let (mut depth, mut count, mut some) = (0_usize, 0, false);
    for (at, byte) in text.iter().enumerate() {
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b'>' if at.checked_sub(1).is_some_and(|before| text[before] == b'=') => {}
            b')' | b']' | b'}' | b'>' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some((count + usize::from(some), at + 1));
                }
            }
            b',' if depth == 1 => {
                count += 1;
                some = false;
            }
            byte if !byte.is_ascii_whitespace() => some = true,
            _ => {}
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_and_a_file_are_named_as_classes_are() {
        for (package, namespace) in [
            ("react-day-picker", "ReactDayPicker"),
            ("@stripe/stripe-js", "Stripe.StripeJs"),
            ("zod", "Zod"),
            ("date-fns", "DateFns"),
        ] {
            assert_eq!(namespace_of(package), namespace);
        }
        let files = ["app/Components/Ui/alert-dialog.tsx", "app/Orders/WeekChart.tsx", "app/Orders/Order.sharp"];
        let scripts = Scripts::new(["react-day-picker", "zod"].into_iter(), files.iter().map(|file| (*file).into()));
        for (import, holds) in [
            ("ReactDayPicker.DayPicker", true),
            ("Zod", true),
            ("ZodLike", false),
            ("App.Components.Ui.AlertDialog.AlertDialogTrigger", true),
            ("App.Orders.WeekChart", true),
            ("App.Orders.Order", false),
        ] {
            assert_eq!(scripts.holds(import.as_bytes()), holds, "{import}");
        }
    }

    #[test]
    fn a_file_says_which_members_it_calls() {
        let scripts = Scripts::new(["date-fns"].into_iter(), std::iter::empty());
        let source = b"import DateFns;\nimport DateFns.Locale;\nimport Sharp.Time.Date;\nreturn DateFns.addDays(DateFns.addDays(day, 1), this.DateFns.no);";
        let called = scripts.called(source);

        assert_eq!(called.len(), 1);
        assert_eq!(
            called[0].members.iter().map(|one| (one.name.as_str(), one.given)).collect::<Vec<_>>(),
            [("addDays", Some((2, 2)))]
        );
    }

    #[test]
    fn a_function_shows_how_many_parameters_it_takes() {
        let code = b"private void pick(Date? day, Map<string, int> more) {}\n private async void none() {}";
        for (value, count) in [
            ("(Date day) => f(day)", Some((1, false))),
            ("async () => { }", Some((0, true))),
            ("day => 1", Some((1, false))),
            ("this.pick", Some((2, false))),
            ("this.none", Some((0, true))),
            ("this.onPick", None),
            ("(a + b)", None),
        ] {
            assert_eq!(parameters(value.as_bytes(), code), count, "{value}");
        }
    }
}
