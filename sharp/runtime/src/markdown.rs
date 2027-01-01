//! The HTML and the plain text of a Markdown text, for `Sharp.Text.Markdown`.
//!
//! It is CommonMark with GFM's tables, strikethrough, task lists and autolinks, as pulldown-cmark reads them. That crate
//! reads no bare address as a link, so GFM's autolinks are found here.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::ops::Range;

use memchr::memchr;
use memchr::memchr3_iter;
use memchr::memmem;
use pulldown_cmark::CowStr;
use pulldown_cmark::Event;
use pulldown_cmark::LinkType;
use pulldown_cmark::OffsetIter;
use pulldown_cmark::Options;
use pulldown_cmark::Parser;
use pulldown_cmark::Tag;
use pulldown_cmark::TagEnd;
use pulldown_cmark::html::push_html;

use crate::html::ENT_HTML5;
use crate::html::ENT_QUOTES;
use crate::html::html_entity_decode;
use crate::value::Text;

/// The bits of `options` of [`html`], one for each field of `MarkdownOptions`.
pub const ALLOW_RAW_HTML: i64 = 1;
pub const ALLOW_UNSAFE_LINKS: i64 = 2;
pub const TABLES: i64 = 4;
pub const STRIKETHROUGH: i64 = 8;
pub const TASK_LISTS: i64 = 16;
pub const AUTOLINKS: i64 = 32;

/// `Internal.markdownHtml`: a byte of `markdown` that is no UTF-8 reads as U+FFFD.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_markdown_html(markdown: ManuallyDrop<Text>, options: i64) -> Text {
    Text::new(html(&String::from_utf8_lossy(&markdown), options).into_bytes())
}

/// `Internal.markdownPlainText`: as [`sharp_markdown_html`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_markdown_plain_text(markdown: ManuallyDrop<Text>) -> Text {
    Text::new(plain_text(&String::from_utf8_lossy(&markdown)).into_bytes())
}

/// The HTML of `markdown`.
#[must_use]
pub fn html(markdown: &str, options: i64) -> String {
    let markdown = &*without_null(markdown);
    let syntax = syntax_of(options);
    let links = if options & AUTOLINKS != 0 { autolinks(markdown, syntax) } else { Vec::new() };
    let source = masked(markdown, &links);
    let mut html = String::with_capacity(markdown.len() + markdown.len() / 2);
    push_html(&mut html, Events::new(markdown, &source, &links, options));

    html
}

/// What a reader sees of `markdown`, with no syntax: a blank line between two blocks, a line for each item of a tight
/// list and each row of a table, and a space between the cells of a row.
#[must_use]
pub fn plain_text(markdown: &str) -> String {
    let markdown = &*without_null(markdown);
    let options = ALLOW_RAW_HTML | ALLOW_UNSAFE_LINKS | TABLES | STRIKETHROUGH | TASK_LISTS;
    let mut plain = PlainText::default();
    for event in Events::new(markdown, markdown, &[], options) {
        plain.take(event);
    }

    plain.finish()
}

/// `markdown` with U+FFFD for each U+0000, as CommonMark says.
fn without_null(markdown: &str) -> Cow<'_, str> {
    if memchr(b'\0', markdown.as_bytes()).is_none() {
        return Cow::Borrowed(markdown);
    }

    Cow::Owned(markdown.replace('\0', "\u{FFFD}"))
}

fn syntax_of(options: i64) -> Options {
    let mut syntax = Options::empty();
    syntax.set(Options::ENABLE_TABLES, options & TABLES != 0);
    syntax.set(Options::ENABLE_STRIKETHROUGH, options & STRIKETHROUGH != 0);
    syntax.set(Options::ENABLE_TASKLISTS, options & TASK_LISTS != 0);

    syntax
}

/// The events of a Markdown text, without what its options refuse, and with the links [`autolinks`] found in it.
struct Events<'text> {
    markdown: &'text str,
    parsed: OffsetIter<'text>,
    links: std::slice::Iter<'text, Autolink>,
    /// The link the next text may hold, or is inside.
    link: Option<&'text Autolink>,
    /// Whether `link` is given, so the rest of its text is not.
    linked: bool,
    /// What a text with links in it became, given one event at a time.
    ready: VecDeque<Event<'text>>,
    /// Whether each open link and image is left out, its text kept.
    left_out: Vec<bool>,
    /// Whether the next text is the address of a `<https://example.com>`.
    in_address: bool,
    options: i64,
}

impl<'text> Events<'text> {
    /// `source` is `markdown`, or its [`masked`] copy.
    fn new(markdown: &'text str, source: &'text str, links: &'text [Autolink], options: i64) -> Self {
        let mut links = links.iter();

        Self {
            markdown,
            parsed: Parser::new_ext(source, syntax_of(options)).into_offset_iter(),
            link: links.next(),
            linked: false,
            links,
            ready: VecDeque::new(),
            left_out: Vec::new(),
            in_address: false,
            options,
        }
    }

    /// Gives `text`, which stands at `range`, with each of `links` in it as a link.
    fn text(&mut self, text: CowStr<'text>, range: Range<usize>) {
        let mut at = range.start;
        while let Some(link) = self.link.filter(|link| link.range.start < range.end) {
            if link.range.end > at && !self.linked {
                self.linked = true;
                self.ready.extend(part(&text, &range, at..link.range.start.max(at)));
                // A table's cell writes a `|` as `\|`.
                let address = decoded(&self.markdown[link.range.clone()].replace("\\|", "|"));
                self.ready.push_back(Event::Start(Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url: format!("{}{address}", link.scheme).into(),
                    title: "".into(),
                    id: "".into(),
                }));
                self.ready.push_back(Event::Text(address.into()));
                self.ready.push_back(Event::End(TagEnd::Link));
            }
            at = at.max(link.range.end);
            if at > range.end {
                return;
            }
            self.link = self.links.next();
            self.linked = false;
        }
        if at == range.start {
            self.ready.push_back(Event::Text(text));
        } else {
            self.ready.extend(part(&text, &range, at..range.end));
        }
    }
}

/// What `text`, which stands at `range`, holds at `wanted`.
fn part<'text>(text: &str, range: &Range<usize>, wanted: Range<usize>) -> Option<Event<'text>> {
    let found = text.get(wanted.start - range.start..wanted.end - range.start)?;

    (!found.is_empty()).then(|| Event::Text(found.to_owned().into()))
}

impl<'text> Iterator for Events<'text> {
    type Item = Event<'text>;

    fn next(&mut self) -> Option<Event<'text>> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Some(event);
            }
            let (event, range) = self.parsed.next()?;
            match event {
                Event::Html(_) | Event::InlineHtml(_) if self.options & ALLOW_RAW_HTML == 0 => {}
                Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                    self.in_address = link_type == LinkType::Autolink;
                    let dest_url = if self.in_address { decoded(&dest_url).into() } else { dest_url };
                    if self.opens(&dest_url) {
                        return Some(Event::Start(Tag::Link { link_type, dest_url, title, id }));
                    }
                }
                Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                    if self.opens(&dest_url) {
                        return Some(Event::Start(Tag::Image { link_type, dest_url, title, id }));
                    }
                }
                Event::End(TagEnd::Link | TagEnd::Image) => {
                    if self.left_out.pop() != Some(true) {
                        return Some(event);
                    }
                }
                Event::Text(text) if std::mem::take(&mut self.in_address) => {
                    return Some(Event::Text(decoded(&text).into()));
                }
                Event::Text(text) => self.text(text, range),
                event => return Some(event),
            }
        }
    }
}

impl Events<'_> {
    /// Whether the link or image of `address` stays, which its end asks for.
    fn opens(&mut self, address: &str) -> bool {
        let left_out = self.options & ALLOW_UNSAFE_LINKS == 0 && runs_script(address);
        self.left_out.push(left_out);

        !left_out
    }
}

/// Whether a browser reads the scheme of `address` as one of the three `Url.parse` refuses. It drops control characters
/// and spaces before the scheme, and tabs and line breaks in it.
fn runs_script(address: &str) -> bool {
    let address = address.trim_start_matches(|character: char| character <= ' ');
    let read =
        address.bytes().filter(|byte| !matches!(byte, b'\t' | b'\n' | b'\r')).map(|byte| byte.to_ascii_lowercase());

    ["javascript:", "vbscript:", "data:"].iter().any(|scheme| read.clone().take(scheme.len()).eq(scheme.bytes()))
}

/// `address` with each entity in it as the character it names.
fn decoded(address: &str) -> String {
    let decoded = html_entity_decode(address.as_bytes(), ENT_QUOTES | ENT_HTML5, None, &mut |_| {});

    String::from_utf8_lossy(&decoded).into_owned()
}

/// A bare address in a Markdown text, which GFM reads as a link.
#[derive(Debug)]
struct Autolink {
    range: Range<usize>,
    /// What its link starts with that the address leaves out.
    scheme: &'static str,
}

/// `markdown`, with each character of `links` that is syntax in its text as a letter, so an address such as
/// `https://example.com/__init__.py` stays one text. Every byte keeps its place.
fn masked<'text>(markdown: &'text str, links: &[Autolink]) -> Cow<'text, str> {
    let mut source = Cow::Borrowed(markdown);
    for link in links {
        for (at, character) in markdown[link.range.clone()].match_indices(['*', '_', '~', '`', '[', ']', '&', '\\']) {
            let at = link.range.start + at;
            // `\|` keeps an address in its cell of a table.
            if character != "\\" || markdown.as_bytes().get(at + 1) != Some(&b'|') {
                source.to_mut().replace_range(at..=at, "x");
            }
        }
    }

    source
}

/// The bare addresses in `markdown`, as GFM's autolinks extension finds them: in text, outside links, images and code.
fn autolinks(markdown: &str, syntax: Options) -> Vec<Autolink> {
    let mut links = Vec::new();
    if ["://", "www.", "@"].iter().all(|mark| memmem::find(markdown.as_bytes(), mark.as_bytes()).is_none()) {
        return links;
    }
    let mut run: Option<Run> = None;
    // How many links, images and blocks of code and HTML are open.
    let mut closed_to_links = 0usize;
    let mut starts_line = true;
    for (event, range) in Parser::new_ext(markdown, syntax).into_offset_iter() {
        match event {
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_) | Tag::HtmlBlock) => {
                closed_to_links += 1;
            }
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                closed_to_links -= 1;
                starts_line = false;
            }
            Event::Text(_) if closed_to_links == 0 => {
                match &mut run {
                    Some(run) if run.goes_on_at(markdown, range.start) => run.range.end = range.end,
                    _ => {
                        if let Some(run) = run.replace(Run { range, starts_line }) {
                            run.addresses(markdown, &mut links);
                        }
                    }
                }
                starts_line = false;
            }
            Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough) => {}
            Event::Start(_) | Event::SoftBreak | Event::HardBreak | Event::TaskListMarker(_) => starts_line = true,
            _ => starts_line = false,
        }
    }
    if let Some(run) = run {
        run.addresses(markdown, &mut links);
    }

    links
}

/// Text of one line with no code, link or HTML in it.
struct Run {
    range: Range<usize>,
    starts_line: bool,
}

impl Run {
    /// Whether only the marks of emphasis and escapes stand between it and the text at `start`.
    fn goes_on_at(&self, markdown: &str, start: usize) -> bool {
        markdown
            .as_bytes()
            .get(self.range.end..start)
            .is_some_and(|between| between.iter().all(|byte| matches!(byte, b'*' | b'_' | b'~' | b'\\')))
    }

    fn addresses(&self, markdown: &str, links: &mut Vec<Autolink>) {
        let text = &markdown[..self.range.end];
        // Where the last address ended, and the next may start.
        let mut from = self.range.start;
        for at in memchr3_iter(b'w', b':', b'@', &text.as_bytes()[self.range.clone()]) {
            let at = self.range.start + at;
            if at < from {
                continue;
            }
            let found = match text.as_bytes()[at] {
                b'w' if text[at..].starts_with("www.") && self.opens_at(markdown, at) => {
                    web_address(text, at..at, "http://")
                }
                b':' if text[at..].starts_with("://") => {
                    let start =
                        from + text[from..at].trim_end_matches(|before: char| before.is_ascii_alphabetic()).len();

                    if ["https", "http", "ftp"].iter().any(|scheme| text[start..at].eq_ignore_ascii_case(scheme)) {
                        web_address(text, start..at + "://".len(), "")
                    } else {
                        None
                    }
                }
                b'@' => email_address(text, from, at),
                _ => None,
            };
            if let Some(link) = found {
                from = link.range.end;
                links.push(link);
            }
        }
    }

    /// Whether a `www.` at `start` opens an address: at a line's start, or after a space or one of `*`, `_`, `~` and `(`.
    fn opens_at(&self, markdown: &str, start: usize) -> bool {
        (self.starts_line && start == self.range.start)
            || markdown[..start]
                .chars()
                .next_back()
                .is_none_or(|before| before.is_whitespace() || matches!(before, '*' | '_' | '~' | '('))
    }
}

/// The longest name DNS holds, which bounds how far a domain is read.
const LONGEST_DOMAIN: usize = 253;

/// The address whose scheme and `://` stand at `mark`, or whose `www.` starts there, when a domain follows it.
fn web_address(text: &str, mark: Range<usize>, scheme: &'static str) -> Option<Autolink> {
    let rest = &text[mark.end..];
    // A name holds a letter of any script, and an emoji.
    let domain = domain(rest, |character| {
        character.is_ascii_alphanumeric() || !character.is_ascii() && !character.is_whitespace()
    })?;
    // `http://localhost` is an address, and `www` alone is none.
    let only_www = !scheme.is_empty() && !domain.contains('.');
    if only_www || domain.rsplit('.').take(2).any(|label| label.contains('_')) {
        return None;
    }
    let length = rest
        .find(|character: char| character.is_whitespace() || character.is_control() || character == '<')
        .unwrap_or(rest.len());

    Some(Autolink { range: mark.start..mark.end + ending(&rest[..length]), scheme })
}

/// The address whose `@` stands at `at`, and that starts at `from` or after it.
fn email_address(text: &str, from: usize, at: usize) -> Option<Autolink> {
    let before = &text[from..at];
    let name = before.trim_end_matches(|character: char| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '+')
    });
    let rest = &text[at + 1..];
    let domain = domain(rest, |character| character.is_ascii_alphanumeric())?;
    if name.len() == before.len() || !domain.contains('.') || domain.ends_with(['-', '_']) {
        return None;
    }
    let scheme = ["mailto:", "xmpp:"].into_iter().find(|scheme| {
        name.strip_suffix(scheme).is_some_and(|outside| !outside.ends_with(|before: char| before.is_alphanumeric()))
    });
    let mut end = at + 1 + domain.len();
    if scheme == Some("xmpp:")
        && let Some(resource) = text[end..].strip_prefix('/')
    {
        let length = resource
            .find(|character: char| !character.is_ascii_alphanumeric() && !matches!(character, '@' | '.'))
            .unwrap_or(resource.len());
        let resource = resource[..length].trim_end_matches('.');
        end += if resource.is_empty() { 0 } else { "/".len() + resource.len() };
    }
    let start = from + name.len() - scheme.map_or(0, str::len);

    Some(Autolink { range: start..end, scheme: if scheme.is_some() { "" } else { "mailto:" } })
}

/// The domain `text` starts with: labels of `letter`s, `-` and `_`, with a period between two.
fn domain(text: &str, letter: impl Fn(char) -> bool) -> Option<&str> {
    let mut characters = text.char_indices();
    let length = characters
        .by_ref()
        .take(LONGEST_DOMAIN)
        .find(|&(_, character)| !letter(character) && !matches!(character, '-' | '_' | '.'))
        .map(|(at, _)| at)
        .or_else(|| characters.next().is_none().then_some(text.len()))?;
    let domain = text[..length].trim_end_matches('.');

    domain.split('.').all(|label| !label.is_empty()).then_some(domain)
}

/// Where the address at the start of `text` ends: before punctuation that closes the sentence around it, a `)` it opens
/// none for, an entity, and the `\` that escapes what follows.
fn ending(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut end = text.len();
    let mut unopened = text.matches(')').count().saturating_sub(text.matches('(').count());
    while end > 0 {
        match bytes[end - 1] {
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' | b'\\' => end -= 1,
            b')' if unopened > 0 => {
                unopened -= 1;
                end -= 1;
            }
            b';' => {
                let named = text[..end - 1].trim_end_matches(|character: char| character.is_ascii_alphanumeric());
                if !named.ends_with('&') || named.len() == end - 1 {
                    break;
                }
                end = named.len() - 1;
            }
            _ => break,
        }
    }

    end
}

/// The plain text read so far.
#[derive(Debug, Default)]
struct PlainText {
    text: String,
    /// What stands between it and the next words.
    gap: Gap,
    /// Where the last block of code ended, whose spaces stay.
    kept: usize,
    /// How many lists are open.
    lists: usize,
    in_code: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    #[default]
    None,
    Space,
    Line,
    Blank,
}

impl PlainText {
    fn take(&mut self, event: Event<'_>) {
        match event {
            Event::Text(text) if self.in_code => {
                self.open_gap();
                self.text.push_str(&text);
            }
            Event::Text(text) => {
                let spaced = self.gap != Gap::None || self.text.is_empty() || self.text.ends_with(' ');
                let text = if spaced { text.trim_start_matches(' ') } else { &*text };
                if !text.is_empty() {
                    self.open_gap();
                    self.text.push_str(text);
                }
            }
            Event::Code(text) => {
                self.open_gap();
                self.text.push_str(&text);
            }
            Event::SoftBreak | Event::End(TagEnd::TableCell) => self.leave(Gap::Space),
            Event::HardBreak | Event::End(TagEnd::Item | TagEnd::TableHead | TagEnd::TableRow) => self.leave(Gap::Line),
            Event::InlineHtml(tag) if breaks_line(&tag) => self.leave(Gap::Line),
            Event::Start(Tag::List(_)) => {
                self.lists += 1;
                self.leave(Gap::Line);
            }
            Event::End(TagEnd::List(_)) => {
                self.lists -= 1;
                self.leave(if self.lists == 0 { Gap::Blank } else { Gap::Line });
            }
            Event::Start(Tag::CodeBlock(_)) => {
                self.in_code = true;
                self.leave(Gap::Line);
            }
            Event::End(TagEnd::CodeBlock) => {
                self.in_code = false;
                if self.gap == Gap::None && self.text.ends_with('\n') {
                    self.text.pop();
                }
                self.kept = self.text.len();
                self.leave(Gap::Blank);
            }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::BlockQuote(_) | Tag::HtmlBlock) => {
                self.leave(Gap::Line);
            }
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::BlockQuote(_) | TagEnd::HtmlBlock | TagEnd::Table,
            )
            | Event::Rule => self.leave(Gap::Blank),
            _ => {}
        }
    }

    fn leave(&mut self, gap: Gap) {
        self.gap = self.gap.max(gap);
    }

    fn open_gap(&mut self) {
        let gap = std::mem::take(&mut self.gap);
        if gap == Gap::None || self.text.is_empty() {
            return;
        }
        self.end_line();
        self.text.push_str(match gap {
            Gap::None => "",
            Gap::Space => " ",
            Gap::Line => "\n",
            Gap::Blank => "\n\n",
        });
    }

    /// Takes out the spaces the last line ends with.
    fn end_line(&mut self) {
        let end = self.text.trim_end_matches(' ').len();
        self.text.truncate(end.max(self.kept));
    }

    fn finish(mut self) -> String {
        self.end_line();

        self.text
    }
}

/// Whether `tag` is a `<br>`.
fn breaks_line(tag: &str) -> bool {
    tag.get(1..3).is_some_and(|name| name.eq_ignore_ascii_case("br"))
        && !tag[3..].starts_with(|character: char| character.is_ascii_alphanumeric() || character == '-')
}
