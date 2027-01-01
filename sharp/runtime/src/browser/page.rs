//! The page a program draws.
//!
//! A view draws itself whole each time, as a game draws a frame: [`open`](sharp_page_open) says which template stands
//! in a place, and each call after it gives the value of one slot of the template. The page keeps what every slot held
//! last, so a drawing that gives the same value again changes nothing, and one that gives another changes the one node
//! that shows it. Nothing has to say what changed, so the page never shows an old value.
//!
//! What an event calls is asked for the same way: the page is drawn once more, which changes nothing, and the view gives
//! the handler of the one slot that is asked for. A row with a button then costs what one without costs, and its handler
//! always has the values the page shows.
//!
//! The changes are words in a list, and the text they need stands in one other. `page.js` runs the list at once when
//! the drawing ends, so one call leaves the program for each drawing, and the browser decodes the text once.

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::value::Key;
use crate::value::Keyed;
use crate::value::Reference;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Makes the changes, whose text is `length` bytes at `text`.
    safe fn change(changes: *const u32, count: usize, text: *const u8, length: usize);
    /// Puts the page the server sent under the program's nodes, as the steps say, and gives whether all of it was there.
    safe fn adopt(steps: *const u32, count: usize) -> bool;
    /// The number that `bridge.js` keeps the element of a node by.
    safe fn element(node: u32) -> u32;
}

/// The node every view is drawn in. `page.js` gives it this number.
const ROOT: u32 = 1;
/// No node, no region and no block.
const NONE: u32 = 0;

/// The changes, as `page.js` reads them. Each is followed by as many words as its comment names.
mod changes {
    /// The lengths of a template's structure and of its HTML.
    pub(super) const TEMPLATE: u32 = 1;
    /// The length of an attribute's or an event's name, which takes the next number.
    pub(super) const NAME: u32 = 2;
    /// A template and its first node.
    pub(super) const CLONE: u32 = 3;
    /// A node and the length of its text.
    pub(super) const TEXT: u32 = 4;
    /// A node and the number that is its text.
    pub(super) const NUMBER: u32 = 5;
    /// An element, a name, and the length of the attribute's value.
    pub(super) const ATTRIBUTE: u32 = 6;
    /// An element, a name, and 1 or 0.
    pub(super) const FLAG: u32 = 7;
    /// An element, a name, and the length of the property's value.
    pub(super) const PROPERTY: u32 = 8;
    /// An element, a name, and 1 or 0.
    pub(super) const SWITCH: u32 = 9;
    /// The first and the last of the nodes that move, the element they go in, and the node they go before.
    pub(super) const INSERT: u32 = 10;
    /// The first and the last of the nodes that leave.
    pub(super) const REMOVE: u32 = 11;
    /// An element that loses all it holds.
    pub(super) const CLEAR: u32 = 12;
    /// The first of the numbers no node has any more, and how many.
    pub(super) const FREE: u32 = 13;
    /// The first of two numbers, the element, the node before which it goes, and the length of the HTML.
    pub(super) const HTML: u32 = 14;
    /// An element and a name.
    pub(super) const REMOVE_ATTRIBUTE: u32 = 15;
    /// The name of an event the page listens to from now on.
    pub(super) const LISTEN: u32 = 16;
}

/// The steps over the page the server sent.
mod steps {
    /// Passes one element.
    pub(super) const PASS: u32 = 1;
    /// Goes into the element passed last.
    pub(super) const ENTER: u32 = 2;
    /// Goes back out of it.
    pub(super) const LEAVE: u32 = 3;
    /// Gives the node passed last the number that follows.
    pub(super) const NUMBER: u32 = 4;
    /// Passes text of the length that follows, and gives it the number after that, or none where that is 0.
    pub(super) const TEXT: u32 = 5;
    /// Keeps its number in the element passed last, for its events.
    pub(super) const MARK: u32 = 6;
    /// Passes the HTML of the length that follows, whose first and last node get the number after that and the next.
    pub(super) const HTML: u32 = 7;
}

/// Where the nodes of a region go.
#[derive(Clone, Copy)]
enum Before {
    /// Before this node of the template.
    Node(u32),
    /// Before what the region of this slot shows, or what that goes before.
    Region(u32),
    /// Last in the element.
    End,
}

/// What the value of a slot is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    /// An attribute or a property.
    Named,
    Event,
    Region,
    /// What is done with an element once it stands in the page.
    Attach,
    /// The attributes and the events that a component hands on to one of its elements.
    Given,
}

/// What a slot of a template is.
struct Spec {
    kind: Kind,
    /// The node it changes, or the element a region is in, or [`OUTSIDE`] for the one the block itself is in.
    node: u32,
    name: u32,
    before: Before,
    /// The region is all its element holds.
    alone: bool,
    /// The template has the attribute, which is empty.
    empty: bool,
}

/// The element a block is in, which its template doesn't hold.
const OUTSIDE: u32 = u32::MAX;

struct Template {
    /// The literal that names it, which stays where it is.
    literal: *const u8,
    text: Text,
    /// Where its structure starts and ends in the literal.
    structure: (usize, usize),
    nodes: u32,
    slots: Box<[Spec]>,
    first: First,
    last: u32,
}

/// What a block starts with.
#[derive(Clone, Copy)]
enum First {
    Node(u32),
    Region(u32),
}

/// What a slot held when it was drawn last.
enum Slot {
    Fresh,
    Absent,
    Int(i64),
    Bool(bool),
    Text(Text),
    Region(u32),
    /// What runs when the element leaves.
    Leaves(Reference),
    /// The attributes that were handed on, each with its name.
    Given(Vec<(u32, Self)>),
}

/// A template in the page.
struct Block {
    template: u32,
    nodes: u32,
    slots: u32,
    /// The region it stands in.
    region: u32,
    /// It is not in the page yet.
    fresh: bool,
}

/// A place in a block that shows other blocks.
struct Region {
    /// The block, or [`NONE`] for the region of the whole page.
    block: u32,
    slot: u32,
    /// The component drawn here, which lives as long as it is.
    component: Option<Reference>,
    /// What an `@await` shown here waits for.
    load: Option<Reference>,
    shows: Shows,
}

enum Shows {
    Nothing,
    Block(u32),
    Rows(Vec<Row>),
    Html { html: Text, nodes: u32 },
}

struct Row {
    block: u32,
    key: Key,
}

/// The rows of a region while they are drawn.
struct Drawing {
    region: u32,
    old: Vec<Row>,
    /// Which of the old rows were drawn again.
    taken: Vec<bool>,
    /// The first old row that the next is looked for at.
    at: usize,
    /// Where each old row is by its key, once one did not stand where it did.
    places: Option<Keyed>,
    rows: Vec<Row>,
    /// Where each of the rows stood, or [`NEW`].
    from: Vec<u32>,
    /// A row stands behind one it stood before.
    moved: bool,
}

const NEW: u32 = u32::MAX;

/// Runs of numbers, each of which is given out again once it is given back.
struct Runs {
    free: Vec<Vec<u32>>,
    end: u32,
}

impl Runs {
    fn take(&mut self, length: u32) -> u32 {
        if let Some(run) = self.free.get_mut(length as usize).and_then(Vec::pop) {
            return run;
        }
        let run = self.end;
        self.end += length;

        run
    }

    fn give(&mut self, run: u32, length: u32) {
        if length == 0 {
            return;
        }
        let length = length as usize;
        if self.free.len() <= length {
            self.free.resize_with(length + 1, Vec::new);
        }
        self.free[length].push(run);
    }
}

/// Values by number, whose places are used again.
struct Slab<T> {
    values: Vec<Option<T>>,
    free: Vec<u32>,
}

impl<T> Slab<T> {
    const fn new() -> Self {
        Self { values: Vec::new(), free: Vec::new() }
    }

    fn add(&mut self, value: T) -> u32 {
        if let Some(place) = self.free.pop() {
            self.values[place as usize - 1] = Some(value);

            return place;
        }
        self.values.push(Some(value));

        self.values.len() as u32
    }

    fn get(&self, place: u32) -> Option<&T> {
        self.values.get((place as usize).wrapping_sub(1))?.as_ref()
    }

    fn get_mut(&mut self, place: u32) -> Option<&mut T> {
        self.values.get_mut((place as usize).wrapping_sub(1))?.as_mut()
    }

    fn take(&mut self, place: u32) -> Option<T> {
        let value = self.values.get_mut((place as usize).wrapping_sub(1))?.take();
        if value.is_some() {
            self.free.push(place);
        }

        value
    }
}

struct Page {
    changes: Vec<u32>,
    /// Where the last change that frees nodes starts.
    freed: usize,
    text: Vec<u8>,
    templates: Vec<Template>,
    /// The template a block was made of last.
    latest: u32,
    names: Vec<Text>,
    /// The names of the events the page listens to.
    heard: Vec<u32>,
    blocks: Slab<Block>,
    regions: Slab<Region>,
    slots: Vec<Slot>,
    slot_runs: Runs,
    node_runs: Runs,
    /// The block whose slots are given now, and the region the next is opened in.
    block: u32,
    region: u32,
    drawings: Vec<Drawing>,
    /// The blocks and the slots of the handlers an event asks for, and what the drawing gave of them.
    wanted: Vec<(u32, u32)>,
    /// The name of that event.
    event: u32,
    /// The slot of the open block that takes what is handed on now.
    given: u32,
    found: Vec<Option<Reference>>,
    /// The nodes stand in the page the server sent, so the first drawing makes none.
    adopting: bool,
    /// What the server's page can't hold, the elements with what each component of a package is given, until the nodes
    /// have their numbers.
    late: Vec<(u32, u32, Text)>,
    /// What to do with new elements once they stand in the page, each with the block and the slot of its `@attach`.
    attached: Vec<(u32, u32, Reference)>,
    /// What to run for the elements that left.
    left: Vec<Reference>,
    /// The element that something is done with now, and the slot that says so.
    element: (u32, u32),
}

thread_local! {
    static PAGE: RefCell<Page> = const { RefCell::new(Page {
        changes: Vec::new(),
        freed: 0,
        text: Vec::new(),
        templates: Vec::new(),
        latest: 0,
        names: Vec::new(),
        heard: Vec::new(),
        blocks: Slab::new(),
        regions: Slab::new(),
        slots: Vec::new(),
        slot_runs: Runs { free: Vec::new(), end: 0 },
        node_runs: Runs { free: Vec::new(), end: ROOT + 1 },
        block: NONE,
        region: NONE,
        drawings: Vec::new(),
        wanted: Vec::new(),
        event: 0,
        given: 0,
        found: Vec::new(),
        adopting: false,
        late: Vec::new(),
        attached: Vec::new(),
        left: Vec::new(),
        element: (NONE, 0),
    }) };
}

/// How many units of UTF-16 the text has, which JavaScript counts a text in.
fn units(text: &[u8]) -> u32 {
    if text.is_ascii() {
        return text.len() as u32;
    }

    // Each character counts at its first byte, and one of four bytes counts twice.
    text.iter().map(|&byte| u32::from(byte & 0xc0 != 0x80) + u32::from(byte >= 0xf0)).sum()
}

/// Reads the number at the start of `text`, and gives what follows it.
fn number(text: &[u8]) -> (u32, &[u8]) {
    let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let value = text[..digits].iter().fold(0, |value, digit| value * 10 + u32::from(digit - b'0'));

    (value, &text[digits..])
}

impl Page {
    /// The template of the literal.
    fn template(&mut self, literal: &Text) -> u32 {
        let address = literal.as_ptr();
        if self.templates.get(self.latest as usize).is_some_and(|template| template.literal == address) {
            return self.latest;
        }
        let known = self.templates.iter().position(|template| template.literal == address);
        self.latest = known.map_or_else(|| self.read_template(literal), |known| known as u32);

        self.latest
    }

    /// Reads a template: a line of the number of its nodes, its first and its last, and its slots, then a line of its
    /// structure, and then its HTML.
    fn read_template(&mut self, literal: &Text) -> u32 {
        let head = memchr::memchr(b'\n', literal).unwrap_or(0);
        let end = memchr::memchr(b'\n', &literal[head + 1..]).map_or(head, |at| head + 1 + at);
        let mut words = literal[..head].split(|&byte| byte == b' ');
        let mut word = || words.next().unwrap_or_default();
        let (nodes, _) = number(word());
        let first = match word() {
            [b'@', region @ ..] => First::Region(number(region).0),
            node => First::Node(number(node).0),
        };
        let (last, _) = number(word());
        let slots = words
            .map(|slot| {
                let (node, rest) = if let [b'^', rest @ ..] = slot { (OUTSIDE, rest) } else { number(slot) };
                match rest {
                    [b'!', name @ ..] => {
                        let name = self.hear(name);

                        Spec { kind: Kind::Event, node, name, before: Before::End, alone: false, empty: false }
                    }
                    [b'*', ..] => {
                        Spec { kind: Kind::Attach, node, name: 0, before: Before::End, alone: false, empty: false }
                    }
                    [b'&', ..] => {
                        Spec { kind: Kind::Given, node, name: 0, before: Before::End, alone: false, empty: false }
                    }
                    [b':', name @ ..] => {
                        let (empty, name) = (name == b"class", self.name(name));

                        Spec { kind: Kind::Named, node, name, before: Before::End, alone: false, empty }
                    }
                    [b'<', region @ ..] => {
                        let before = match region {
                            [b'@', region @ ..] => Before::Region(number(region).0),
                            [b'.'] | [] => Before::End,
                            node => Before::Node(number(node).0),
                        };

                        Spec { kind: Kind::Region, node, name: 0, before, alone: region.is_empty(), empty: false }
                    }
                    _ => Spec { kind: Kind::Text, node, name: 0, before: Before::End, alone: false, empty: false },
                }
            })
            .collect();
        let (structure, html) = (&literal[head + 1..end], &literal[end + 1..]);
        let change = [changes::TEMPLATE, self.say(structure), self.say(html)];
        self.changes.extend(change);
        let literal = (literal.as_ptr(), literal.clone());
        let structure = (head + 1, end);
        self.templates.push(Template { literal: literal.0, text: literal.1, structure, nodes, slots, first, last });

        self.templates.len() as u32 - 1
    }

    /// The number of a name.
    fn name(&mut self, name: &[u8]) -> u32 {
        if let Some(known) = self.names.iter().position(|known| **known == *name) {
            return known as u32;
        }
        let change = [changes::NAME, self.say(name)];
        self.changes.extend(change);
        self.names.push(Text::copied(name));

        self.names.len() as u32 - 1
    }

    /// The number of the name of an event, which the page listens to from now on.
    fn hear(&mut self, name: &[u8]) -> u32 {
        let name = self.name(name);
        if !self.heard.contains(&name) {
            self.heard.push(name);
            self.changes.extend([changes::LISTEN, name]);
        }

        name
    }

    /// Where the element that is handed attributes keeps the one of the name, with the element and the name's number.
    fn handed(&mut self, name: &[u8]) -> Option<(&mut Slot, u32, u32)> {
        let name = self.name(name);
        let (held, node, _) = self.slot(self.given)?;
        if !matches!(held, Slot::Given(_)) {
            *held = Slot::Given(Vec::new());
        }
        let Slot::Given(attributes) = held else {
            return None;
        };
        let at = attributes.iter().position(|(held, _)| *held == name).unwrap_or_else(|| {
            attributes.push((name, Slot::Fresh));

            attributes.len() - 1
        });

        Some((&mut attributes[at].1, node, name))
    }

    /// Hands the text on, as an attribute or as a property.
    fn hand_text(&mut self, name: &[u8], text: &Text, kind: u32) {
        let Some((held, node, name)) = self.handed(name) else {
            return;
        };
        if matches!(held, Slot::Text(held) if **held == **text) {
            return;
        }
        *held = Slot::Text(text.clone());
        if !self.adopting {
            let change = [kind, node, name, self.say(text)];
            self.changes.extend(change);
        }
    }

    /// Hands the flag on, as an attribute or as a property.
    fn hand_flag(&mut self, name: &[u8], on: bool, kind: u32) {
        let Some((held, node, name)) = self.handed(name) else {
            return;
        };
        if matches!(held, Slot::Bool(held) if *held == on) || !on && matches!(held, Slot::Fresh) {
            return;
        }
        *held = Slot::Bool(on);
        self.change(&[kind, node, name, u32::from(on)]);
    }

    /// Adds the text to what the changes say, and gives its length as JavaScript counts it.
    fn say(&mut self, text: &[u8]) -> u32 {
        self.text.extend_from_slice(text);

        units(text)
    }

    fn change(&mut self, change: &[u32]) {
        if !self.adopting {
            self.changes.extend_from_slice(change);
        }
    }

    fn spec(&self, block: &Block, slot: u32) -> &Spec {
        &self.templates[block.template as usize].slots[slot as usize]
    }

    /// The element the region is in.
    fn element(&self, region: u32) -> u32 {
        let Some(Region { block, slot, .. }) = self.regions.get(region) else {
            return ROOT;
        };
        let Some(block) = self.blocks.get(*block) else {
            return ROOT;
        };
        match self.spec(block, *slot).node {
            OUTSIDE => self.element(block.region),
            node => block.nodes + node,
        }
    }

    /// The node that what the region shows goes before, or [`NONE`] at the end of its element.
    fn after(&self, region: u32) -> u32 {
        let Some(Region { block, slot, .. }) = self.regions.get(region) else {
            return NONE;
        };
        let Some(block) = self.blocks.get(*block) else {
            return NONE;
        };
        match self.spec(block, *slot).before {
            Before::Node(node) => block.nodes + node,
            Before::Region(next) => self.first_from(block, next),
            Before::End => NONE,
        }
    }

    /// The first node of what the region of the slot shows, or the one that goes after it.
    fn first_from(&self, block: &Block, slot: u32) -> u32 {
        let Slot::Region(region) = self.slots[(block.slots + slot) as usize] else {
            return match self.spec(block, slot).before {
                Before::Node(node) => block.nodes + node,
                Before::Region(next) => self.first_from(block, next),
                Before::End => NONE,
            };
        };
        let first = match self.regions.get(region).map(|region| &region.shows) {
            Some(Shows::Block(shown)) => self.first(*shown),
            Some(Shows::Rows(rows)) => rows.first().map_or(NONE, |row| self.first(row.block)),
            Some(Shows::Html { nodes, .. }) => *nodes,
            _ => NONE,
        };

        if first == NONE { self.after(region) } else { first }
    }

    /// The first node of a block in the page. A block not in the page yet has none there.
    fn first(&self, block: u32) -> u32 {
        let Some(held) = self.blocks.get(block).filter(|block| !block.fresh) else {
            return NONE;
        };
        match self.templates[held.template as usize].first {
            First::Node(node) => held.nodes + node,
            First::Region(slot) => self.first_from(held, slot),
        }
    }

    fn last(&self, block: u32) -> u32 {
        self.blocks.get(block).map_or(NONE, |block| block.nodes + self.templates[block.template as usize].last)
    }

    /// Makes a block of the template, which the region shows once it is closed.
    fn make(&mut self, template: u32, region: u32) -> u32 {
        let held = &self.templates[template as usize];
        let (count, slot_count) = (held.nodes, held.slots.len() as u32);
        let nodes = self.node_runs.take(count);
        let slots = self.slot_runs.take(slot_count);
        let end = self.slot_runs.end as usize;
        if self.slots.len() < end {
            self.slots.resize_with(end, || Slot::Fresh);
        }
        let block = self.blocks.add(Block { template, nodes, slots, region, fresh: true });
        self.change(&[changes::CLONE, template, nodes]);

        block
    }

    /// Gives up the numbers, the handlers and the components of a block whose nodes left the page.
    fn forget(&mut self, block: u32) {
        let Some(Block { template, nodes, slots, .. }) = self.blocks.take(block) else {
            return;
        };
        let held = &self.templates[template as usize];
        let (count, slot_count) = (held.nodes, held.slots.len() as u32);
        for slot in slots..slots + slot_count {
            match std::mem::replace(&mut self.slots[slot as usize], Slot::Fresh) {
                Slot::Region(region) => {
                    if let Some(region) = self.regions.take(region) {
                        self.forget_shown(region.shows);
                    }
                }
                Slot::Leaves(run) => self.left.push(run),
                _ => {}
            }
        }
        self.slot_runs.give(slots, slot_count);
        self.free(nodes, count);
    }

    fn forget_shown(&mut self, shows: Shows) {
        match shows {
            Shows::Nothing => {}
            Shows::Block(block) => self.forget(block),
            Shows::Rows(rows) => {
                for row in rows {
                    self.forget(row.block);
                }
            }
            Shows::Html { nodes, .. } => self.free(nodes, 2),
        }
    }

    /// Gives the numbers of nodes back. Blocks made one after another often leave so, and share one change.
    fn free(&mut self, nodes: u32, count: u32) {
        self.node_runs.give(nodes, count);
        if self.adopting || count == 0 {
            return;
        }
        if let Some([changes::FREE, first, held]) = self.changes.get_mut(self.freed..)
            && *first + *held == nodes
        {
            *held += count;

            return;
        }
        self.freed = self.changes.len();
        self.changes.extend([changes::FREE, nodes, count]);
    }

    /// Takes the block's nodes out of the page.
    fn remove(&mut self, block: u32) {
        let (first, last) = (self.first(block), self.last(block));
        if first != NONE {
            self.change(&[changes::REMOVE, first, last]);
        }
        self.forget(block);
    }

    /// Takes out all the region shows.
    fn empty(&mut self, region: u32) {
        let Some(held) = self.regions.get_mut(region) else {
            return;
        };
        let shows = std::mem::replace(&mut held.shows, Shows::Nothing);
        held.component = None;
        self.take_out(region, shows);
    }

    /// Takes out what the region showed.
    fn take_out(&mut self, region: u32, shows: Shows) {
        if matches!(shows, Shows::Nothing) {
            return;
        }
        let held = self.regions.get(region).and_then(|region| Some((self.blocks.get(region.block)?, region.slot)));
        if held.is_some_and(|(block, slot)| self.spec(block, slot).alone) {
            let element = self.element(region);
            self.change(&[changes::CLEAR, element]);
            self.forget_shown(shows);

            return;
        }
        match shows {
            Shows::Nothing => {}
            Shows::Block(block) => self.remove(block),
            Shows::Rows(rows) => {
                for row in rows {
                    self.remove(row.block);
                }
            }
            Shows::Html { nodes, .. } => {
                self.change(&[changes::REMOVE, nodes, nodes + 1]);
                self.free(nodes, 2);
            }
        }
    }

    /// The region of a slot of the block that is open.
    fn region(&mut self, slot: u32) -> u32 {
        let Some(block) = self.blocks.get(self.block) else {
            return NONE;
        };
        let place = (block.slots + slot) as usize;
        if let Slot::Region(region) = self.slots[place] {
            return region;
        }
        let region =
            self.regions.add(Region { block: self.block, slot, component: None, load: None, shows: Shows::Nothing });
        self.slots[place] = Slot::Region(region);

        region
    }

    /// Opens the template in the region.
    fn open(&mut self, literal: &Text, region: u32) {
        let template = self.template(literal);
        let shown = match self.regions.get(region) {
            Some(Region { shows: Shows::Block(block), .. }) => *block,
            _ => NONE,
        };
        if self.blocks.get(shown).is_some_and(|block| block.template == template) {
            self.block = shown;

            return;
        }
        let held = self.regions.get_mut(region).map(|held| std::mem::replace(&mut held.shows, Shows::Nothing));
        if let Some(held) = held {
            self.take_out(region, held);
        }
        let block = self.make(template, region);
        if let Some(region) = self.regions.get_mut(region) {
            region.shows = Shows::Block(block);
        }
        self.block = block;
    }

    /// Closes the block that is open, which puts a new one in the page. A row goes there with the other rows.
    fn close(&mut self) {
        let Some(block) = self.blocks.get(self.block) else {
            return;
        };
        let (region, fresh) = (block.region, block.fresh);
        let row = self.drawings.last().is_some_and(|drawing| drawing.region == region);
        if fresh && !row {
            self.insert(self.block, region, self.after(region));
        }
        self.block = self.regions.get(region).map_or(NONE, |region| region.block);
    }

    /// Puts a block in the element of the region, before the node. It moves one that stands in the page.
    fn insert(&mut self, block: u32, region: u32, before: u32) {
        if let Some(held) = self.blocks.get_mut(block) {
            held.fresh = false;
        }
        let change = [changes::INSERT, self.first(block), self.last(block), self.element(region), before];
        self.change(&change);
    }

    /// The block of the row of the key, which stands at the next place.
    fn row(&mut self, literal: &Text, key: Key) {
        let template = self.template(literal);
        let Some(drawing) = self.drawings.last_mut() else {
            return;
        };
        let found = drawing.find(&key).filter(|&at| {
            let block = self.blocks.get(drawing.old[at].block);

            !drawing.taken[at] && block.is_some_and(|block| block.template == template)
        });
        if let Some(at) = found {
            drawing.taken[at] = true;
            drawing.moved |= at < drawing.at;
            drawing.at = at + 1;
            self.block = drawing.old[at].block;
            drawing.rows.push(Row { block: self.block, key });
            drawing.from.push(at as u32);

            return;
        }
        let region = drawing.region;
        self.block = self.make(template, region);
        if let Some(drawing) = self.drawings.last_mut() {
            drawing.rows.push(Row { block: self.block, key });
            drawing.from.push(NEW);
        }
    }

    /// Puts the rows in the page in the order they were drawn, moving as few as it takes.
    fn end_rows(&mut self) {
        let Some(Drawing { region, old, taken, rows, from, moved, .. }) = self.drawings.pop() else {
            return;
        };
        let alone =
            self.regions.get(region).and_then(|held| Some(self.spec(self.blocks.get(held.block)?, held.slot).alone));
        if alone == Some(true) && !old.is_empty() && !taken.contains(&true) {
            self.take_out(region, Shows::Rows(old));
        } else {
            for (row, taken) in old.into_iter().zip(taken) {
                if !taken {
                    self.remove(row.block);
                }
            }
        }
        let after = self.after(region);
        if moved {
            let stays = longest_rising(&from);
            let mut stays = stays.iter().rev().peekable();
            let mut before = after;
            for (place, row) in rows.iter().enumerate().rev() {
                if stays.peek().is_some_and(|&&stay| stay as usize == place) {
                    stays.next();
                } else {
                    self.insert(row.block, region, before);
                }
                before = self.first(row.block);
            }
        } else {
            // The rows that stood here keep their order, so each new one goes before the next of them.
            let mut olds = (0..rows.len()).filter(|&place| from[place] != NEW).peekable();
            for (place, row) in rows.iter().enumerate() {
                if from[place] == NEW {
                    while olds.next_if(|&old| old < place).is_some() {}
                    let before = olds.peek().map_or(after, |&old| self.first(rows[old].block));
                    self.insert(row.block, region, before);
                }
            }
        }
        if let Some(region) = self.regions.get_mut(region) {
            self.block = region.block;
            region.shows = if rows.is_empty() { Shows::Nothing } else { Shows::Rows(rows) };
        }
    }

    /// Where the slot of the open block keeps its value, and the node and the name it changes.
    fn slot(&mut self, slot: u32) -> Option<(&mut Slot, u32, u32)> {
        let block = self.blocks.get(self.block)?;
        let Spec { node, name, .. } = *self.spec(block, slot);
        let (place, node) = (block.slots + slot, block.nodes + node);

        Some((&mut self.slots[place as usize], node, name))
    }

    /// Keeps the text in the slot, and gives the node and the name it changes where it is another than it was.
    fn keep_text(&mut self, slot: u32, text: &Text) -> Option<(u32, u32)> {
        let block = self.blocks.get(self.block)?;
        let &Spec { node, name, empty, .. } = self.spec(block, slot);
        let (place, node) = (block.slots + slot, block.nodes + node);
        let held = &mut self.slots[place as usize];
        match held {
            Slot::Text(held) if held.as_ptr() == text.as_ptr() && held.len() == text.len() || **held == **text => {
                return None;
            }
            Slot::Fresh if empty && text.is_empty() => return None,
            _ => {}
        }
        *held = Slot::Text(text.clone());

        Some((node, name))
    }

    /// Keeps the flag in the slot, as [`Self::keep_text`] keeps a text.
    fn keep_flag(&mut self, slot: u32, on: bool) -> Option<(u32, u32)> {
        let (held, node, name) = self.slot(slot)?;
        // A new element has no flag.
        if matches!(held, Slot::Bool(held) if *held == on) || !on && matches!(held, Slot::Fresh) {
            return None;
        }
        *held = Slot::Bool(on);

        Some((node, name))
    }

    /// Writes the steps over the server's page for a block whose template it was written by.
    fn write_steps(&self, block: u32, steps: &mut Vec<u32>) {
        let Some(held) = self.blocks.get(block) else {
            return;
        };
        let template = &self.templates[held.template as usize];
        let mut structure = &template.text[template.structure.0..template.structure.1];
        let (mut node, mut slots) = (held.nodes, 0_usize);
        // The slots of each kind stand in the order of their nodes.
        let mut next = |kind: Kind| {
            let at = template.slots.iter().skip(slots).position(|spec| spec.kind == kind)?;
            slots += at + 1;

            self.slots.get(held.slots as usize + slots - 1)
        };
        while let [kind, rest @ ..] = structure {
            structure = rest;
            match kind {
                b'.' => steps.push(steps::PASS),
                b'(' => steps.push(steps::ENTER),
                b')' => steps.push(steps::LEAVE),
                b'=' => {
                    steps.extend([steps::NUMBER, node]);
                    node += 1;
                }
                b'!' => steps.push(steps::MARK),
                b'#' => {
                    let (length, rest) = number(structure);
                    structure = rest;
                    steps.extend([steps::TEXT, length, NONE]);
                }
                b'~' => {
                    steps.extend([steps::TEXT, 0, node]);
                    node += 1;
                }
                b'$' => {
                    let length = match next(Kind::Text) {
                        Some(Slot::Text(text)) => units(text),
                        Some(Slot::Int(value)) => itoa::Buffer::new().format(*value).len() as u32,
                        _ => 0,
                    };
                    steps.extend([steps::TEXT, length, node]);
                    node += 1;
                }
                b'@' => {
                    if let Some(Slot::Region(region)) = next(Kind::Region)
                        && let Some(region) = self.regions.get(*region)
                    {
                        self.write_shown_steps(&region.shows, steps);
                    }
                }
                _ => {}
            }
        }
    }

    fn write_shown_steps(&self, shows: &Shows, steps: &mut Vec<u32>) {
        match shows {
            Shows::Nothing => {}
            Shows::Block(block) => self.write_steps(*block, steps),
            Shows::Rows(rows) => {
                for row in rows {
                    self.write_steps(row.block, steps);
                }
            }
            Shows::Html { html, nodes } => {
                steps.extend([steps::HTML, html.as_ptr() as u32, html.len() as u32, *nodes]);
            }
        }
    }
}

impl Drawing {
    /// Where the old row of the key stands.
    fn find(&mut self, key: &Key) -> Option<usize> {
        if self.old.get(self.at).is_some_and(|row| row.key == *key) {
            return Some(self.at);
        }
        if self.old.is_empty() {
            return None;
        }
        let places = self.places.get_or_insert_with(|| {
            let mut places = Keyed::new(false);
            for (at, row) in self.old.iter().enumerate() {
                places.put(row.key.clone(), [at as u64, 0]);
            }

            places
        });

        places.find(key).map(|place| place[0] as usize)
    }
}

/// The places of the longest run of rising numbers in `from`, without those that are [`NEW`].
fn longest_rising(from: &[u32]) -> Vec<u32> {
    // `ends` holds, for each length, the place of the smallest number a run of it ends with.
    let (mut ends, mut before): (Vec<u32>, Vec<u32>) = (Vec::new(), vec![NEW; from.len()]);
    for (place, &number) in from.iter().enumerate() {
        if number == NEW {
            continue;
        }
        let length = ends.partition_point(|&end| from[end as usize] < number);
        if let Some(previous) = length.checked_sub(1) {
            before[place] = ends[previous];
        }
        match ends.get_mut(length) {
            Some(end) => *end = place as u32,
            None => ends.push(place as u32),
        }
    }
    let mut at = ends.last().copied().unwrap_or(NEW);
    for end in ends.iter_mut().rev() {
        *end = at;
        at = before[at as usize];
    }

    ends
}

fn page<R>(run: impl FnOnce(&mut Page) -> R) -> R {
    PAGE.with_borrow_mut(run)
}

/// Opens the template in the region `slot` of the open block.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_open_in(slot: i64, template: ManuallyDrop<Text>) {
    page(|page| {
        let region = page.region(slot as u32);
        page.open(&template, region);
    });
}

/// Opens the template in the region that was entered, which a view draws itself in.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_open(template: ManuallyDrop<Text>) {
    page(|page| {
        let region = page.region;
        page.open(&template, region);
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_close() {
    page(Page::close);
}

/// The region `slot` shows nothing.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_none(slot: i64) {
    page(|page| {
        let region = page.region(slot as u32);
        page.empty(region);
    });
}

/// Enters the region `slot`, and gives the component that is drawn there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_component(slot: i64) -> Option<Reference> {
    page(|page| {
        page.region = page.region(slot as u32);

        page.regions.get(page.region)?.component.clone()
    })
}

/// Keeps the component in the region that was entered.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hold(component: ManuallyDrop<Reference>) {
    let component = Reference::clone(&component);
    page(|page| {
        let region = page.region;
        if let Some(region) = page.regions.get_mut(region) {
            region.component = Some(component);
        }
    });
}

/// What the `@await` in the region `slot` waits for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_load(slot: i64) -> Option<Reference> {
    page(|page| {
        let region = page.region(slot as u32);

        page.regions.get(region)?.load.clone()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_keep_load(slot: i64, load: ManuallyDrop<Reference>) {
    let load = Reference::clone(&load);
    page(|page| {
        let region = page.region(slot as u32);
        if let Some(region) = page.regions.get_mut(region) {
            region.load = Some(load);
        }
    });
}

/// Whether the first drawing still takes the server's page.
pub(crate) fn adopts() -> bool {
    page(|page| page.adopting)
}

/// Forgets all that was drawn, which the browser took out of the page.
pub(crate) fn forget() {
    page(|page| {
        page.empty(1);
        page.changes.clear();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rows(slot: i64) {
    page(|page| {
        let region = page.region(slot as u32);
        let shows = page.regions.get_mut(region).map(|held| std::mem::replace(&mut held.shows, Shows::Nothing));
        let old = match shows {
            Some(Shows::Rows(rows)) => rows,
            Some(other) => {
                page.take_out(region, other);

                Vec::new()
            }
            None => Vec::new(),
        };
        let (taken, rows, from) =
            (vec![false; old.len()], Vec::with_capacity(old.len()), Vec::with_capacity(old.len()));
        page.drawings.push(Drawing { region, old, taken, at: 0, places: None, rows, from, moved: false });
    });
}

/// Opens the row of a whole number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row(template: ManuallyDrop<Text>, key: i64) {
    page(|page| page.row(&template, Key::Word(key)));
}

/// Opens the row of a text.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row_of(template: ManuallyDrop<Text>, key: ManuallyDrop<Text>) {
    page(|page| page.row(&template, Key::Text(Text::clone(&key))));
}

/// Opens the next row, which has no key.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_next_row(template: ManuallyDrop<Text>) {
    page(|page| {
        let at = page.drawings.last().map_or(0, |drawing| drawing.rows.len());
        page.row(&template, Key::Word(at as i64));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_end_rows() {
    page(Page::end_rows);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_text(slot: i64, text: ManuallyDrop<Text>) {
    page(|page| {
        if let Some((node, _)) = page.keep_text(slot as u32, &text)
            && !page.adopting
        {
            let change = [changes::TEXT, node, page.say(&text)];
            page.changes.extend(change);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_number(slot: i64, number: i64) {
    page(|page| {
        let Some((held, node, _)) = page.slot(slot as u32) else {
            return;
        };
        if matches!(held, Slot::Int(held) if *held == number) {
            return;
        }
        *held = Slot::Int(number);
        if page.adopting {
            return;
        }
        let change = match i32::try_from(number) {
            Ok(number) => [changes::NUMBER, node, number.cast_unsigned()],
            Err(_) => [changes::TEXT, node, page.say(itoa::Buffer::new().format(number).as_bytes())],
        };
        page.changes.extend(change);
    });
}

fn write_named(slot: i64, text: &Text, kind: u32) {
    page(|page| {
        let Some((node, name)) = page.keep_text(slot as u32, text) else {
            return;
        };
        if !page.adopting {
            let change = [kind, node, name, page.say(text)];
            page.changes.extend(change);
        } else if *page.names[name as usize] == *b"props" {
            page.late.push((node, name, text.clone()));
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_attribute(slot: i64, text: ManuallyDrop<Text>) {
    write_named(slot, &text, changes::ATTRIBUTE);
}

/// The element has no attribute of the slot.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_no_attribute(slot: i64) {
    page(|page| {
        let Some((held, node, name)) = page.slot(slot as u32) else {
            return;
        };
        if !matches!(held, Slot::Fresh | Slot::Absent) {
            *held = Slot::Absent;
            page.change(&[changes::REMOVE_ATTRIBUTE, node, name]);
        }
    });
}

/// The value of a field, which the visitor changes too, so it is written even where the last drawing gave the same.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_property(slot: i64, text: ManuallyDrop<Text>) {
    write_named(slot, &text, changes::PROPERTY);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_flag(slot: i64, on: bool) {
    page(|page| {
        if let Some((node, name)) = page.keep_flag(slot as u32, on) {
            page.change(&[changes::FLAG, node, name, u32::from(on)]);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_switch(slot: i64, on: bool) {
    page(|page| {
        if let Some((node, name)) = page.keep_flag(slot as u32, on) {
            page.change(&[changes::SWITCH, node, name, u32::from(on)]);
        }
    });
}

/// Whether an event asks for the handler of the slot.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_wants(slot: i64) -> bool {
    page(|page| !page.wanted.is_empty() && page.wanted.contains(&(page.block, slot as u32)))
}

/// Gives the handler of the slot that is asked for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_on(slot: i64, handler: ManuallyDrop<Reference>) {
    let handler = Reference::clone(&handler);
    page(|page| {
        let asked = (page.block, slot as u32);
        if let Some(at) = page.wanted.iter().position(|wanted| *wanted == asked) {
            page.found[at] = Some(handler);
        }
    });
}

/// Hands what follows on to the element of the slot.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand(slot: i64) {
    page(|page| page.given = slot as u32);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_attribute(name: ManuallyDrop<Text>, text: ManuallyDrop<Text>) {
    page(|page| page.hand_text(&name, &text, changes::ATTRIBUTE));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_property(name: ManuallyDrop<Text>, text: ManuallyDrop<Text>) {
    page(|page| page.hand_text(&name, &text, changes::PROPERTY));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_flag(name: ManuallyDrop<Text>, on: bool) {
    page(|page| page.hand_flag(&name, on, changes::FLAG));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_switch(name: ManuallyDrop<Text>, on: bool) {
    page(|page| page.hand_flag(&name, on, changes::SWITCH));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_none(name: ManuallyDrop<Text>) {
    page(|page| {
        let Some((held, node, name)) = page.handed(&name) else {
            return;
        };
        if !matches!(held, Slot::Fresh | Slot::Absent) {
            *held = Slot::Absent;
            page.change(&[changes::REMOVE_ATTRIBUTE, node, name]);
        }
    });
}

/// Whether the element that is handed on to is asked for its handler of the event.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_wants(name: ManuallyDrop<Text>) -> bool {
    page(|page| {
        let name = page.hear(&name);

        page.event == name && page.wanted.contains(&(page.block, page.given))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hand_on(handler: ManuallyDrop<Reference>) {
    let given = page(|page| page.given);
    sharp_page_on(i64::from(given), handler);
}

/// The region `slot` shows the HTML.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_html(slot: i64, html: ManuallyDrop<Text>) {
    page(|page| {
        let region = page.region(slot as u32);
        if let Some(Region { shows: Shows::Html { html: held, .. }, .. }) = page.regions.get(region)
            && **held == **html
        {
            return;
        }
        page.empty(region);
        if html.is_empty() {
            return;
        }
        let nodes = page.node_runs.take(2);
        if !page.adopting {
            let change = [changes::HTML, nodes, page.element(region), page.after(region), page.say(&html)];
            page.changes.extend(change);
        }
        if let Some(region) = page.regions.get_mut(region) {
            region.shows = Shows::Html { html: Text::clone(&html), nodes };
        }
    });
}

/// Starts a drawing of the whole page.
pub(crate) fn begin(adopting: bool) {
    page(|page| {
        page.adopting |= adopting;
        if page.regions.get(1).is_none() {
            page.regions.add(Region { block: NONE, slot: 0, component: None, load: None, shows: Shows::Nothing });
        }
        page.region = 1;
        page.block = NONE;
        page.drawings.clear();
    });
}

/// Ends a drawing, and changes the page. Gives false where the server's page is not the one that was drawn.
pub(crate) fn end() -> bool {
    page(|page| {
        // A page that waits for its data shows what the server sent until then.
        let drawn = page.regions.get(1).is_some_and(|region| !matches!(region.shows, Shows::Nothing));
        let adopted = !page.adopting || !drawn || {
            page.adopting = false;
            let mut steps = Vec::new();
            if let Some(region) = page.regions.get(1) {
                page.write_shown_steps(&region.shows, &mut steps);
            }
            // The templates' names come first, since the steps number the blocks' events by them.
            page.send();

            adopt(steps.as_ptr(), steps.len())
        };
        for (node, name, text) in std::mem::take(&mut page.late) {
            let change = [changes::PROPERTY, node, name, page.say(&text)];
            page.changes.extend(change);
        }
        page.send();

        adopted
    })
}

/// Whether the element of the slot is new.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_attaches(slot: i64) -> bool {
    page(|page| matches!(page.slot(slot as u32), Some((Slot::Fresh, ..))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_attach(slot: i64, run: ManuallyDrop<Reference>) {
    let run = Reference::clone(&run);
    page(|page| {
        let block = page.block;
        if let Some((held, ..)) = page.slot(slot as u32) {
            *held = Slot::Bool(true);
            page.attached.push((block, slot as u32, run));
        }
    });
}

/// Keeps what runs when the element that is handed on now leaves.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_leaves(run: ManuallyDrop<Reference>) {
    let run = Reference::clone(&run);
    page(|page| {
        let (block, slot) = page.element;
        if let Some(block) = page.blocks.get(block) {
            page.slots[(block.slots + slot) as usize] = Slot::Leaves(run);
        }
    });
}

/// The number that `bridge.js` gives the element that is handed on now.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_element() -> i64 {
    let node = page(|page| {
        let (block, slot) = page.element;

        page.blocks.get(block).map_or(NONE, |block| block.nodes + page.spec(block, slot).node)
    });

    i64::from(element(node))
}

/// Hands each new element on, and ends what was done with each that left.
pub(crate) fn hand_on(call: impl Fn(&Reference)) {
    for run in page(|page| std::mem::take(&mut page.left)) {
        call(&run);
    }
    for (block, slot, run) in page(|page| std::mem::take(&mut page.attached)) {
        page(|page| page.element = (block, slot));
        call(&run);
    }
}

/// Forgets all that was drawn, and takes it out of the page.
pub(crate) fn clear() {
    page(|page| {
        page.empty(1);
        page.changes.extend([changes::CLEAR, ROOT]);
    });
}

/// What the elements of the numbers do on the event of the name, which `draw` asks the views for.
pub(crate) fn handlers(nodes: impl Iterator<Item = u32>, event: u32, draw: impl FnOnce()) -> Vec<Reference> {
    page(|page| {
        // Events are few, so each looks through the blocks.
        let mut wanted = Vec::new();
        for node in nodes {
            let held = page.blocks.values.iter().zip(1..).find_map(|(block, number)| {
                let block = block.as_ref()?;
                let template = &page.templates[block.template as usize];
                let node = node.checked_sub(block.nodes).filter(|&node| node < template.nodes)?;

                Some((number, template, node))
            });
            let Some((number, template, node)) = held else {
                continue;
            };
            for (spec, slot) in template.slots.iter().zip(0..) {
                let asked = spec.kind == Kind::Event && spec.name == event || spec.kind == Kind::Given;
                if asked && spec.node == node {
                    wanted.push((number, slot));
                }
            }
        }
        page.wanted = wanted;
        page.event = event;
        page.found = vec![None; page.wanted.len()];
    });
    draw();

    page(|page| {
        page.wanted.clear();

        std::mem::take(&mut page.found).into_iter().flatten().collect()
    })
}

impl Page {
    fn send(&mut self) {
        if !self.changes.is_empty() {
            change(self.changes.as_ptr(), self.changes.len(), self.text.as_ptr(), self.text.len());
            self.changes.clear();
            self.text.clear();
        }
    }
}
