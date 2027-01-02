//! Writes the HTML of a view that also runs in the browser.
//!
//! The view's one method draws it on both sides. Here each call copies the block's HTML up to the next mark and writes
//! the value there, so a drawing reads each byte once and keeps no tree. sharp/runtime/browser takes the nodes of this
//! HTML as its own, by the comments written here: `<!--5-->` before a text of five UTF-16 units that stands beside
//! other nodes, and `<!--[-->` and `<!--]-->` around a place another block goes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::hash::BuildHasherDefault;
use std::hash::Hasher;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;

use crate::mixed::Mixed;
use crate::names::Words;
use crate::routing;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

/// What every mark of a block's HTML starts with.
const MARK: u8 = 1;

/// What the build wrote for each page, by its name: its number, the modules it runs alone, and the tags of the
/// components of JavaScript's it shows.
fn loads() -> &'static HashMap<&'static [u8], (usize, &'static str, &'static str)> {
    static LOADS: OnceLock<HashMap<&'static [u8], (usize, &'static str, &'static str)>> = OnceLock::new();

    LOADS.get_or_init(|| {
        let text: &'static str = std::fs::read_to_string("public/_app/.loads").unwrap_or_default().leak();
        let pages = text.lines().enumerate().filter_map(|(number, line)| {
            let (page, rest) = line.split_once('\t')?;

            let (parts, links) = rest.split_once('\t')?;

            Some((page.as_bytes(), (number, parts, links)))
        });

        pages.collect()
    })
}

/// A block whose HTML is written up to the piece `at`.
struct Block {
    pieces: &'static [Piece],
    at: usize,
    /// How many of its marks were written.
    node: i64,
    /// Whether it is a row, which the next row of its loop ends.
    row: bool,
}

/// A part of a block's HTML, and the mark after it, where it has one.
struct Piece {
    html: &'static [u8],
    mark: Option<Mark>,
}

#[derive(Default)]
struct Drawing {
    page: Vec<u8>,
    /// The blocks that are open, each inside the one before it.
    blocks: Vec<Block>,
}

/// What the address of a block's HTML is found by: the address itself, spread over the bits the map reads.
#[derive(Default)]
struct Address(u64);

impl Hasher for Address {
    fn write(&mut self, bytes: &[u8]) {
        bytes.iter().for_each(|&byte| self.write_usize(usize::from(byte)));
    }

    fn write_usize(&mut self, word: usize) {
        self.0 = (self.0.rotate_left(5) ^ word as u64).wrapping_mul(0x517C_C1B7_2722_0A95);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

type Known = HashMap<(usize, usize), &'static [Piece], BuildHasherDefault<Address>>;

thread_local! {
    /// The pieces of each block the thread drew, by where its HTML is and its length. A program has as many as it has
    /// blocks.
    static KNOWN: RefCell<Known> = RefCell::new(Known::default());
    /// The drawings that run on the thread, each while the one before it draws what it holds.
    static DRAWINGS: RefCell<Vec<Drawing>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
enum Mark {
    Element,
    Alone,
    Beside,
    Place,
    /// Where the head of a page ends, which is no node of the block's.
    Files,
}

/// What the build wrote for a page's head: the tags of the files each page loads. An app that runs with no build of
/// its pages has none. Under `sharp watch` the page loads again once the next build of the app answers.
fn files() -> &'static str {
    static FILES: OnceLock<String> = OnceLock::new();

    FILES.get_or_init(|| {
        let mut tags = std::fs::read_to_string("public/_app/.head").unwrap_or_default();
        if let Ok(watch) = std::env::var("SHARP_WATCH") {
            tags.push_str(&format!(
                "<script>new EventSource(\"{watch}\").onmessage=function again(){{fetch(location.href,{{method:\"HEAD\"}})\
                 .then(()=>location.reload(),()=>setTimeout(again,50))}}</script>"
            ));
        }

        tags
    })
}

/// The pieces of a block's HTML, which is a literal of the program.
fn pieces(html: &'static [u8]) -> &'static [Piece] {
    KNOWN
        .with_borrow_mut(|known| *known.entry((html.as_ptr() as usize, html.len())).or_insert_with(|| cut(html).leak()))
}

fn cut(mut left: &'static [u8]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    while let Some(found) = memchr::memchr(MARK, left) {
        let (before, mark, after) = if let Some(before) = left[..found].strip_suffix(b"<!--") {
            let mark = match left[found + 1] {
                b'0' => Mark::Alone,
                b'1' => Mark::Beside,
                b'3' => Mark::Files,
                _ => Mark::Place,
            };

            (before, mark, found + b"\x010-->".len())
        } else {
            // The space before an element's mark goes with it.
            (&left[..found - 1], Mark::Element, found + 1)
        };
        pieces.push(Piece { html: before, mark: Some(mark) });
        left = &left[after..];
    }
    pieces.push(Piece { html: left, mark: None });

    pieces
}

impl Drawing {
    /// Writes the block's HTML up to the mark of the node, and gives the mark where it is not written yet.
    fn reach(&mut self, node: i64) -> Option<Mark> {
        let block = self.blocks.last_mut()?;
        while block.node <= node {
            let &Piece { html, mark } = block.pieces.get(block.at)?;
            block.at += 1;
            self.page.extend_from_slice(html);
            if let Some(Mark::Files) = mark {
                self.page.extend_from_slice(files().as_bytes());
                continue;
            }
            block.node += 1;
            if block.node > node || mark.is_none() {
                return mark;
            }
        }

        None
    }

    fn open(&mut self, row: bool) -> i64 {
        self.blocks.push(Block { pieces: &[], at: 0, node: 0, row });

        self.blocks.len() as i64
    }

    /// Writes the rest of the last block.
    fn close(&mut self) {
        let Some(block) = self.blocks.pop() else { return };
        for &Piece { html, mark } in &block.pieces[block.at..] {
            self.page.extend_from_slice(html);
            if let Some(Mark::Files) = mark {
                self.page.extend_from_slice(files().as_bytes());
            }
        }
    }

    /// Goes to the text of the node, which holds `units` UTF-16 units.
    fn to_text(&mut self, node: i64, units: impl FnOnce() -> usize) {
        if let Some(Mark::Beside) = self.reach(node) {
            self.page.extend_from_slice(b"<!--");
            self.page.extend_from_slice(itoa::Buffer::new().format(units()).as_bytes());
            self.page.extend_from_slice(b"-->");
        }
    }

    /// Writes a number, which holds nothing to escape.
    fn number(&mut self, node: i64, value: &[u8]) {
        self.to_text(node, || value.len());
        self.page.extend_from_slice(value);
    }

    fn text(&mut self, node: i64, value: &[u8]) {
        self.to_text(node, || {
            if value.is_ascii() {
                value.len()
            } else {
                String::from_utf8_lossy(value).chars().map(char::len_utf16).sum()
            }
        });
        self.escaped(value);
    }

    fn escaped(&mut self, value: &[u8]) {
        let Some(mut at) = value.iter().position(|&byte| READ[usize::from(byte)]) else {
            return self.page.extend_from_slice(value);
        };
        // A browser reads each wrong sequence of UTF-8 as the replacement character, as the page's code does.
        let text = String::from_utf8_lossy(value);
        let value = text.as_bytes();
        let mut from = 0;
        while let Some(&byte) = value.get(at) {
            let escape: &[u8] = match byte {
                b'&' => b"&amp;",
                b'<' => b"&lt;",
                b'>' => b"&gt;",
                b'"' => b"&quot;",
                b'\'' => b"&#039;",
                // A browser reads a carriage return of its own as a new line.
                b'\r' => b"&#13;",
                _ => {
                    at += 1;
                    continue;
                }
            };
            self.page.extend_from_slice(&value[from..at]);
            self.page.extend_from_slice(escape);
            at += 1;
            from = at;
        }
        self.page.extend_from_slice(&value[from..]);
    }
}

/// The bytes of a text that may not stand in a page as they are.
const READ: [bool; 256] = {
    let mut read = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        read[byte] = byte >= 0x80 || matches!(byte as u8, b'&' | b'<' | b'>' | b'"' | b'\'' | b'\r');
        byte += 1;
    }

    read
};

fn draw<T>(with: impl FnOnce(&mut Drawing) -> T) -> Option<T> {
    DRAWINGS.with_borrow_mut(|drawings| drawings.last_mut().map(with))
}

/// Starts a drawing, and gives its first block.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_begin() -> i64 {
    DRAWINGS.with_borrow_mut(|drawings| {
        drawings.push(Drawing::default());

        drawings.last_mut().map_or(0, |drawing| drawing.open(false))
    })
}

/// Ends the last drawing, and gives its HTML.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_end(_: i64) -> Text {
    let drawing = DRAWINGS.with_borrow_mut(Vec::pop);
    let mut drawing = drawing.unwrap_or_default();
    while !drawing.blocks.is_empty() {
        drawing.close();
    }

    Text::new(drawing.page)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_open(_: i64, html: ManuallyDrop<Text>, _: i64, _: i64) -> bool {
    draw(|drawing| {
        // SAFETY: the HTML is a literal of the program, which lasts as long as it runs.
        let html: &'static [u8] = unsafe { std::slice::from_raw_parts(html.as_ptr(), html.len()) };
        if let Some(block) = drawing.blocks.last_mut() {
            block.pieces = pieces(html);
        }
    });

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_text(_: i64, _: i64, node: i64, value: ManuallyDrop<Text>) -> bool {
    draw(|drawing| drawing.text(node, &value));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_int(_: i64, _: i64, node: i64, value: i64) -> bool {
    draw(|drawing| drawing.number(node, itoa::Buffer::new().format(value).as_bytes()));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_float(_: i64, _: i64, node: i64, value: f64) -> bool {
    draw(|drawing| drawing.number(node, &crate::number::float_text(value, None)));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_attribute(
    _: i64,
    _: i64,
    node: i64,
    name: ManuallyDrop<Text>,
    value: ManuallyDrop<Text>,
) -> bool {
    draw(|drawing| {
        drawing.reach(node);
        drawing.page.push(b' ');
        drawing.page.extend_from_slice(&name);
        drawing.page.extend_from_slice(b"=\"");
        drawing.escaped(&value);
        drawing.page.push(b'"');
    });

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_flag(_: i64, _: i64, node: i64, name: ManuallyDrop<Text>, on: bool) -> bool {
    draw(|drawing| {
        drawing.reach(node);
        if on {
            drawing.page.push(b' ');
            drawing.page.extend_from_slice(&name);
        }
    });

    true
}

/// Writes nothing: only the browser has events.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_listen(
    _: i64,
    _: i64,
    _: i64,
    _: ManuallyDrop<Text>,
    _: ManuallyDrop<Reference>,
    _: bool,
) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_branch(_: i64, _: i64, node: i64, branch: i64) -> i64 {
    draw(|drawing| {
        drawing.reach(node);
        if branch < 0 {
            drawing.page.extend_from_slice(b"<!--[--><!--]-->");
            return 0;
        }
        drawing.page.extend_from_slice(b"<!--[-->");

        drawing.open(false)
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_place(_: i64) -> bool {
    draw(|drawing| {
        drawing.close();
        drawing.page.extend_from_slice(b"<!--]-->");
    });

    true
}

/// Writes markup that was drawn before at the place.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_markup(_: i64, _: i64, node: i64, markup: ManuallyDrop<Text>) -> bool {
    draw(|drawing| {
        drawing.reach(node);
        drawing.page.extend_from_slice(b"<!--[-->");
        drawing.page.extend_from_slice(&markup);
        drawing.page.extend_from_slice(b"<!--]-->");
    });

    true
}

/// A view on the server is made for each drawing, so no place holds one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_held(_: i64, _: i64) -> crate::names::Words {
    crate::names::Words::new(crate::mixed::Mixed::Null)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hold(_: i64, _: i64, _: ManuallyDrop<Reference>) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rows(_: i64, _: i64, node: i64) -> i64 {
    draw(|drawing| {
        drawing.reach(node);
        drawing.page.extend_from_slice(b"<!--[-->");
    });

    0
}

fn row() -> i64 {
    draw(|drawing| {
        if drawing.blocks.last().is_some_and(|block| block.row) {
            drawing.close();
        }

        drawing.open(true)
    })
    .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row_int(_: i64, _: i64) -> i64 {
    row()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row_text(_: i64, _: ManuallyDrop<Text>) -> i64 {
    row()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rows_end(_: i64) -> bool {
    draw(|drawing| {
        if drawing.blocks.last().is_some_and(|block| block.row) {
            drawing.close();
        }
        drawing.page.extend_from_slice(b"<!--]-->");
    });

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_event_text(_: ManuallyDrop<Text>) -> Text {
    Text::new(Vec::new())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_run(_: *const c_void) -> bool {
    true
}

/// The page with what its script starts from: the page's name, and what it was drawn with as JSON, which escapes `<`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_starts(
    markup: ManuallyDrop<Text>,
    name: ManuallyDrop<Text>,
    given: ManuallyDrop<Text>,
) -> Text {
    let body = memchr::memmem::rfind(&markup, b"</body>").unwrap_or(markup.len());
    let (before, after) = markup.split_at(body);
    let program = files().split_once("data-program=\"").and_then(|(_, rest)| rest.split_once('"'));
    let (number, parts, links) = loads().get(&**name).copied().unwrap_or_default();
    let mut script = Vec::new();
    // The browser asks for each file the page starts with at once, where the page's script would ask for it later.
    for file in program.map(|(program, _)| program).into_iter().chain(parts.split_terminator(' ')) {
        script.extend_from_slice(b"<link rel=\"preload\" as=\"fetch\" crossorigin href=\"");
        script.extend_from_slice(file.as_bytes());
        script.extend_from_slice(b"\">");
    }
    script.extend_from_slice(links.as_bytes());
    script.extend_from_slice(b"<script type=\"application/json\" id=\"sharp-page\" data-page=\"");
    script.extend_from_slice(itoa::Buffer::new().format(number).as_bytes());
    script.extend_from_slice(b"\" data-parts=\"");
    script.extend_from_slice(parts.as_bytes());
    script.extend_from_slice(b"\">");
    script.extend_from_slice(&given);
    script.extend_from_slice(b"</script>");
    routing::served(|served| {
        if !served.answers.is_empty() {
            script.extend_from_slice(b"<script type=\"text/plain\" id=\"sharp-answers\">");
            script.extend_from_slice(&served.answers);
            script.extend_from_slice(b"</script>");
        }
    });

    Text::new([before, &script, after].concat())
}

/// A call of the browser alone, which the server never makes.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_fetch(_: ManuallyDrop<Text>, _: ManuallyDrop<Text>) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_fetched(_: i64) -> bool {
    true
}

/// What a request keeps while it draws a page.
#[derive(Default)]
pub struct Served {
    /// What the library keeps for the request, and the objects that answer the page's calls, each with the filters of
    /// the groups it was mapped in.
    pub(crate) shared: Vec<(Vec<Reference>, Reference)>,
    /// The functions that ask for what the page shows, which nothing started yet.
    asks: Vec<Reference>,
    /// Each question with its answer, a line each, as the browser reads them.
    answers: Vec<u8>,
}

/// Keeps what asks for a value the page shows, which the request runs before it answers.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_read(ask: ManuallyDrop<Reference>, _: bool) -> bool {
    let ask = Reference::clone(&ask);
    routing::served(|served| served.asks.push(ask));

    true
}

/// The next of what [`sharp_page_read`] was given, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_asked() -> Option<Reference> {
    routing::served(|served| (!served.asks.is_empty()).then(|| served.asks.remove(0)))
}

/// Keeps the answer to send with the page. A line break is escaped in both, as JSON writes it, and so is `<`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_served(question: ManuallyDrop<Text>, answer: ManuallyDrop<Text>) -> bool {
    routing::served(|served| {
        for line in [&question, &answer] {
            served.answers.extend_from_slice(line);
            served.answers.push(b'\n');
        }
    });

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_shared(at: i64) -> Words {
    let held = routing::shared(at);

    Words::new(held.map_or(Mixed::Null, Mixed::Object))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_share(held: ManuallyDrop<Reference>) -> bool {
    routing::share(Reference::clone(&held));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_go(_: ManuallyDrop<Text>, _: bool) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_refuse(_: ManuallyDrop<Text>) -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_changes() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_status(_: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_answer(_: i64) -> Text {
    Text::new(b"Only the browser sends a call.".to_vec())
}

/// On the server a package's component is an empty element, which the browser draws it in.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_tag(_: i64, _: i64, _: i64, _: ManuallyDrop<Text>) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_give(_: i64, _: i64, _: i64, _: ManuallyDrop<Text>, _: *const Slot) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_hear(_: i64, _: i64, _: i64, _: ManuallyDrop<Text>, _: ManuallyDrop<Reference>, _: bool) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_part() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_draw(_: i64, _: ManuallyDrop<Reference>) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_function(_: ManuallyDrop<Reference>, _: bool) -> i64 {
    0
}

/// No JavaScript runs on the server, so each reach throws there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_reach(_: *const Slot, _: ManuallyDrop<Text>, _: *const Slot, _: i64) -> Words {
    Words::default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_threw() -> Text {
    Text::new(b"A package from npm runs in the browser only, and this is the server.".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(html: &'static [u8], with: impl FnOnce(&mut Drawing)) -> String {
        let mut drawing = Drawing::default();
        drawing.open(false);
        drawing.blocks[0].pieces = pieces(html);
        with(&mut drawing);
        drawing.close();

        String::from_utf8(drawing.page).unwrap()
    }

    #[test]
    fn a_text_is_escaped_and_says_how_long_it_is_beside_others() {
        let page = drawn(b"<p \x01><!--\x010--></p><b>a <!--\x011--> c</b>", |drawing| {
            drawing.reach(0);
            drawing.text(1, b"<i> & \"it's\"\r");
            drawing.text(2, "h\u{e9}\u{1f600}".as_bytes());
        });

        assert_eq!(page, "<p>&lt;i&gt; &amp; &quot;it&#039;s&quot;&#13;</p><b>a <!--4-->h\u{e9}\u{1f600} c</b>");
    }

    #[test]
    fn a_text_that_is_no_utf_8_reads_as_it_does_in_the_browser() {
        let page = drawn(b"<p>a <!--\x011--></p>", |drawing| drawing.text(0, b"x\xffy<"));

        assert_eq!(page, "<p>a <!--4-->x\u{fffd}y&lt;</p>");
    }

    #[test]
    fn a_node_nobody_writes_leaves_what_is_around_it() {
        let page = drawn(b"<p \x01>1<!--\x010--></p><!--\x012-->2", |drawing| drawing.number(1, b"7"));

        assert_eq!(page, "<p>17</p>2");
    }
}
