//! The links of an app's views, against the routes of the app: a link to a path that no route takes is a mistake, as it
//! is in an app with Next.js's typed routes.

use crate::file::File;
use crate::markup;

/// What stands for a value in a path whose text is known but for it.
const VALUE: char = '\u{1}';

/// A path of the app that code or markup opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The path, without its query, each value in it as [`VALUE`].
    path: String,
    /// Where it is written, its quotes apart.
    pub start: usize,
    pub end: usize,
}

impl Link {
    /// The path as its reader wrote it, each value as `{…}`.
    #[must_use]
    pub fn shown(&self) -> String {
        self.path.replace(VALUE, "{…}")
    }
}

/// The paths an app answers.
#[derive(Debug, Default)]
pub struct Paths {
    routes: Vec<String>,
}

impl Paths {
    /// The paths the routes in `files` take, or none where code other than a route may answer any path.
    #[must_use]
    pub fn of<'file>(files: impl Iterator<Item = &'file File>) -> Option<Self> {
        let mut routes = Vec::new();
        for file in files.filter(|file| file.name.ends_with(b".sharp")) {
            let source = file.contents();
            if [&b".fallback("[..], b"request.url", b"requestPath"]
                .iter()
                .any(|word| found(source, word).next().is_some())
            {
                return None;
            }
            for at in found(source, b"new RoutePath<") {
                let open = at + source[at..].iter().position(|&byte| byte == b'(')?;
                let start = open + 1 + source[open + 1..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
                let (path, _) = literal(source, start).filter(|_| source[start] == b'"')?;
                routes.push(path);
            }
        }

        (!routes.is_empty()).then_some(Self { routes })
    }

    /// Whether a route takes the link's path.
    #[must_use]
    pub fn take(&self, link: &Link) -> bool {
        let given: Vec<&str> = link.path.split('/').collect();

        self.routes.iter().any(|route| takes(&route.split('/').collect::<Vec<_>>(), &given))
    }

    /// The route whose path is most like the link's.
    #[must_use]
    pub fn nearest(&self, link: &Link) -> Option<&str> {
        let near = self.routes.iter().map(String::as_str).filter(|route| *route != "/");

        markup::elements::nearest(&link.path, near)
    }
}

/// Whether the segments of a route take those of a path. A value may be any text of one segment, or several.
fn takes(route: &[&str], given: &[&str]) -> bool {
    match (route, given) {
        ([], []) => true,
        ([segment, ..], _) if segment.starts_with("{**") => true,
        ([segment, rest @ ..], []) => segment.starts_with('{') && is_optional(segment) && takes(rest, given),
        ([segment, rest @ ..], [first, others @ ..]) => {
            let fits = if segment.starts_with('{') {
                !first.is_empty() || is_optional(segment)
            } else {
                first.contains(VALUE) || segment == first
            };

            fits && takes(rest, others)
        }
        ([], _) => false,
    }
}

fn is_optional(segment: &str) -> bool {
    segment.trim_end_matches('}').split(':').next().is_some_and(|head| head.ends_with('?'))
}

/// Each place in `source` the word stands.
fn found<'source>(source: &'source [u8], word: &'source [u8]) -> impl Iterator<Item = usize> + 'source {
    memchr::memmem::find_iter(source, word)
}

/// The text of the string or the template that opens at `start`, each value of a template as [`VALUE`], and where it
/// ends, its closing quote apart.
fn literal(source: &[u8], start: usize) -> Option<(String, usize)> {
    let quote = *source.get(start).filter(|quote| matches!(quote, b'"' | b'`'))?;
    let (mut at, mut text) = (start + 1, Vec::new());
    loop {
        match *source.get(at)? {
            byte if byte == quote => return Some((String::from_utf8_lossy(&text).into_owned(), at)),
            b'\\' => return None,
            b'$' if quote == b'`' && source.get(at + 1) == Some(&b'{') => {
                at = markup::elements::value_end(source, at + 2)?;
                text.push(VALUE as u8);
            }
            byte => {
                text.push(byte);
                at += 1;
            }
        }
    }
}

/// The path that the text links to, or none for a page of another site, a place in the page, or what isn't known.
fn path(text: &str) -> Option<String> {
    let path = text.split(['?', '#']).next()?;

    (path.starts_with('/') && !path.starts_with("//") && !path.starts_with(&format!("/{VALUE}")))
        .then(|| path.to_owned())
}

/// The links of the file: each `href` and `action` of its markup, and each path its code opens or sends a visitor to.
#[must_use]
pub fn links_of(file: &File) -> Vec<Link> {
    let source = file.contents();
    let mut links = Vec::new();
    let mut add = |start: usize, text: &str, end: usize| {
        links.extend(path(text).map(|path| Link { path, start, end }));
    };
    if file.name.ends_with(b".sharphtml") {
        for (start, end, literal_text) in markup::links(source) {
            if literal_text {
                add(start, &String::from_utf8_lossy(&source[start..end]), end);
                continue;
            }
            let start = start + source[start..end].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
            // A value that goes on after the text, as `"/a" + b`, is no text.
            if let Some((text, close)) = literal(source, start)
                && source[close + 1..end].trim_ascii().is_empty()
            {
                add(start + 1, &text, close);
            }
        }
    }
    for opens in [&b".navigateTo("[..], b"HttpResponse.redirect("] {
        for at in found(source, opens) {
            let start = at + opens.len();
            let start = start + source[start..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
            if let Some((text, close)) = literal(source, start)
                && source[close + 1..].trim_ascii_start().starts_with(b")")
                    | source[close + 1..].trim_ascii_start().starts_with(b",")
            {
                add(start + 1, &text, close);
            }
        }
    }

    links
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use super::*;
    use crate::file::FileType;

    fn file(name: &'static str, source: &str) -> File {
        File::new(Cow::Borrowed(name.as_bytes()), FileType::Host, None, Cow::Owned(source.as_bytes().to_vec()))
    }

    fn paths(routes: &str) -> Option<Paths> {
        Paths::of([file("app/Web.sharp", routes)].iter())
    }

    #[test]
    fn a_link_to_a_path_no_route_takes_is_found() {
        let paths = paths(
            "new RoutePath<A>(\"/\"); new RoutePath<B>(\"/orders/{id}\"); new RoutePath<C>(\n \"/files/{**rest}\",\n); new RoutePath<D>(\"/team/{name?}\")",
        )
        .unwrap();
        let view = "<a href=\"/\">a</a><a href=\"/ordres/3?x=1\">b</a><a href=@`/orders/${this.id}#top`>c</a>\
            <Link href=\"/files/a/b\" /><a href=\"/team\">d</a><a href=\"/team/ada/x\">e</a><a href=\"//b.test/x\">f</a>\
            <a href=@this.link>g</a><a href=@`/orders/${this.id}/edit`>h</a><form action=\"/orders\"></form>";
        let links = links_of(&file("app/Page.sharphtml", view));
        let wrong: Vec<String> = links.iter().filter(|link| !paths.take(link)).map(Link::shown).collect();

        assert_eq!(wrong, ["/ordres/3", "/team/ada/x", "/orders/{…}/edit", "/orders"]);
        let code = "this.navigation.navigateTo(\"/order/4\", replace: true); HttpResponse.redirect(\"/\" + name);";
        let links = links_of(&file("app/Save.sharp", code));
        assert_eq!(links.len(), 1);
        assert_eq!(&code[links[0].start..links[0].end], "/order/4");
    }

    #[test]
    fn an_app_that_answers_any_path_has_no_wrong_link() {
        assert!(paths("new RoutePath<A>(\"/\"); routes.fallback(this.page)").is_none());
        assert!(paths("new RoutePath<A>(PATH)").is_none());
        assert!(paths("context.response.write(\"hi\")").is_none());
    }
}
