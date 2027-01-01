//! Draws a page, and draws it again after each thing that happens in it.
//!
//! The compiler writes each view as one method that draws it, which runs for the first drawing and for every later one.
//! A [`Block`] is a run of markup that is there whole or not at all: the view itself, a branch of an `@if`, a row of an
//! `@for`. It is cloned from its HTML once, and each place in it that can change has a [`Cell`], which holds what the
//! place shows. So a later drawing works each value out again, and only one that differs reaches the browser. No code
//! says what changed, so none can forget to.

use std::cell::Cell as Kept;
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use crate::hashing::HashMap;
use crate::mixed::Mixed;
use crate::names::Words;
use crate::throw;
use crate::value::Header;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Makes the block's nodes of its HTML, or takes the ones the server sent, and gives the place of the first. The
    /// first and the last node of the block come first, then each node the block changes.
    fn open(html: *const u8, length: usize, nodes: u32, from: u32) -> u32;
    fn text(node: u32, bytes: *const u8, length: usize);
    safe fn number(node: u32, value: f64);
    fn attribute(node: u32, name: *const u8, name_length: usize, bytes: *const u8, length: usize);
    fn flag(node: u32, name: *const u8, name_length: usize, on: u32);
    fn listen(node: u32, event: *const u8, length: usize, handler: u32);
    /// Adds the block whose nodes start at `block` to those the next `place` puts in the page.
    safe fn gather(block: u32);
    safe fn place(before: u32);
    /// Takes the block out of the page, unless what holds it goes too, and forgets its nodes.
    safe fn remove(block: u32, nodes: u32, out: u32);
    /// Takes everything between the first node of `first` and the node `end` out of the page.
    safe fn clear(first: u32, end: u32);
    /// Asks for a turn of the page in so many milliseconds.
    safe fn wake(milliseconds: f64);
}

/// The place of the last of a block's own two nodes, its first and its last.
const ENDS: u32 = 2;

/// What `open` adds to the place of a block's nodes where they are the ones the server sent, which are in the page.
const SENT: u32 = 1 << 31;

const NOWHERE: u32 = u32::MAX;

struct Block {
    /// The place of the block's first node, once it is open.
    nodes: u32,
    count: u32,
    /// The node the block goes before, until it stands in the page.
    from: u32,
    cells: Vec<Cell>,
}

/// What a place of a block shows.
enum Cell {
    Empty,
    Text(Text),
    Number(f64),
    Flag(bool),
    Handler(u32),
    Held(Reference),
    /// What a component of a package was given, as it crossed, and the value, which holds what only its number crossed
    /// of.
    Given(Vec<u8>, Mixed),
    /// The block that stands at the place, and which of the blocks that can stand there it is.
    Branch(i64, Box<Block>),
    Rows(Box<Rows>),
}

/// The rows of an `@for`.
struct Rows {
    /// The node after the last row.
    end: u32,
    rows: Vec<Row>,
    /// The rows of the drawing before this one, each until this one draws it again.
    before: Vec<Option<Row>>,
    /// The place in `before` of the row that comes next where nothing moved.
    next: usize,
    /// The place of each row left in `before`, once one wasn't the next.
    places: HashMap<RowKey, u32>,
    found: bool,
    left: usize,
    /// Whether a drawing of the rows started and didn't end.
    open: bool,
}

struct Row {
    key: RowKey,
    /// The row's place in the drawing before this one, or [`NEW`].
    place: u32,
    block: Box<Block>,
}

const NEW: u32 = u32::MAX;

#[derive(Clone, PartialEq, Eq, Hash)]
enum RowKey {
    Int(i64),
    Text(Vec<u8>),
}

impl Block {
    const fn new(from: u32) -> Self {
        Self { nodes: NOWHERE, count: 0, from, cells: Vec::new() }
    }

    const fn is_open(&self) -> bool {
        self.nodes != NOWHERE
    }

    const fn node(&self, node: i64) -> u32 {
        self.nodes + ENDS + node as u32
    }

    /// Forgets the block, and takes its nodes out of the page where `out` says that nothing around it goes.
    fn close(self, out: bool) {
        for cell in self.cells {
            cell.close();
        }
        if self.nodes != NOWHERE {
            remove(self.nodes, self.count, out.into());
        }
    }
}

impl Cell {
    fn close(self) {
        match self {
            Self::Handler(handler) => {
                let held = HANDLERS.with_borrow_mut(|handlers| handlers.take(handler));
                drop(held);
            }
            Self::Branch(_, block) => block.close(false),
            Self::Rows(rows) => {
                for row in rows.rows {
                    row.block.close(false);
                }
            }
            _ => {}
        }
    }
}

/// The functions the page's events run, each at the number the browser knows it by.
struct Handlers {
    held: Vec<Option<Handler>>,
    free: Vec<u32>,
}

#[derive(Clone)]
struct Handler {
    run: Reference,
    waits: bool,
}

impl Handlers {
    fn add(&mut self, handler: Handler) -> u32 {
        if let Some(place) = self.free.pop() {
            self.held[place as usize] = Some(handler);
            return place;
        }
        self.held.push(Some(handler));

        self.held.len() as u32 - 1
    }

    fn take(&mut self, place: u32) -> Option<Handler> {
        self.free.push(place);

        self.held[place as usize].take()
    }
}

thread_local! {
    static HANDLERS: RefCell<Handlers> = const { RefCell::new(Handlers { held: Vec::new(), free: Vec::new() }) };
    /// The calls that wait, each of which every turn goes on with.
    static TASKS: RefCell<Vec<Task>> = const { RefCell::new(Vec::new()) };
    /// What draws the page.
    static DRAW: RefCell<Option<Reference>> = const { RefCell::new(None) };
    static PARTS: RefCell<Vec<Part>> = const { RefCell::new(Vec::new()) };
    static ROOT: Kept<*mut Block> = const { Kept::new(std::ptr::null_mut()) };
    /// What the calls that reached the server and ended may have changed there, as their count.
    static CHANGES: Kept<u32> = const { Kept::new(0) };
    /// Whether the call that runs now sent anything to the server.
    static CALLED: Kept<bool> = const { Kept::new(false) };
    /// What every page of the tab shares.
    static SHARED: RefCell<Vec<Reference>> = const { RefCell::new(Vec::new()) };
    /// The soonest time a paused call asked for, in milliseconds.
    static SOONEST: Kept<f64> = const { Kept::new(f64::INFINITY) };
}

/// The block compiled code names by the number a function here gave it.
///
/// # Safety
///
/// The block is open, as each is while the method that draws it runs.
unsafe fn block<'block>(number: i64) -> &'block mut Block {
    let at = if number == 0 { ROOT.get() } else { std::ptr::with_exposed_provenance_mut(number as usize) };
    // SAFETY: the caller's contract above.
    unsafe { &mut *at }
}

fn numbered(block: &mut Block) -> i64 {
    std::ptr::from_mut(block).expose_provenance() as i64
}

/// Makes the block's nodes of `html`, the first time it is drawn.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_open(at: i64, html: ManuallyDrop<Text>, nodes: i64, cells: i64) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    if block.is_open() {
        return;
    }
    block.count = nodes as u32 + ENDS;
    // SAFETY: the browser reads the HTML before the call returns.
    let made = unsafe { open(html.as_ptr(), html.len(), block.count, block.from) };
    block.nodes = made & !SENT;
    if made & SENT != 0 {
        block.from = NOWHERE;
    }
    block.cells.reserve_exact(cells as usize);
    block.cells.extend(std::iter::repeat_with(|| Cell::Empty).take(cells as usize));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_text(at: i64, cell: i64, node: i64, value: ManuallyDrop<Text>) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    if let Cell::Text(shown) = held
        && same(shown, &value)
    {
        return;
    }
    // SAFETY: the browser reads the text before the call returns.
    unsafe { text(node, value.as_ptr(), value.len()) };
    *held = Cell::Text(Text::clone(&value));
}

#[inline]
fn same(one: &Text, two: &Text) -> bool {
    std::ptr::eq(one.as_ptr(), two.as_ptr()) && one.len() == two.len() || **one == **two
}

/// The largest `int` a JavaScript number holds exactly.
const EXACT: u64 = 1 << 53;

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_int(at: i64, cell: i64, node: i64, value: i64) {
    if value.unsigned_abs() > EXACT {
        let written = Text::new(itoa::Buffer::new().format(value).as_bytes().to_vec());
        return sharp_page_text(at, cell, node, ManuallyDrop::new(written));
    }
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    if !matches!(held, Cell::Number(shown) if *shown == value as f64) {
        number(node, value as f64);
        *held = Cell::Number(value as f64);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_float(at: i64, cell: i64, node: i64, value: f64) {
    let written = crate::number::float_text(value, None);
    sharp_page_text(at, cell, node, ManuallyDrop::new(Text::new(written)));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_attribute(
    at: i64,
    cell: i64,
    node: i64,
    name: ManuallyDrop<Text>,
    value: ManuallyDrop<Text>,
) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    if let Cell::Text(shown) = held
        && same(shown, &value)
    {
        return;
    }
    // An element starts with no class, which is what an empty one says.
    let stands = matches!(held, Cell::Empty) && value.is_empty() && **name == *b"class";
    if !stands {
        // SAFETY: the browser reads both texts before the call returns.
        unsafe { attribute(node, name.as_ptr(), name.len(), value.as_ptr(), value.len()) };
    }
    *held = Cell::Text(Text::clone(&value));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_flag(at: i64, cell: i64, node: i64, name: ManuallyDrop<Text>, on: bool) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    if !matches!(held, Cell::Flag(shown) if *shown == on) {
        // SAFETY: the browser reads the name before the call returns.
        unsafe { flag(node, name.as_ptr(), name.len(), on.into()) };
        *held = Cell::Flag(on);
    }
}

/// Runs `run` at each event of the name on the node. Each drawing gives the function anew, as it may hold other values.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_listen(
    at: i64,
    cell: i64,
    node: i64,
    event: ManuallyDrop<Text>,
    run: ManuallyDrop<Reference>,
    waits: bool,
) {
    sharp_page_hear(at, cell, node, event, Reference::clone(&run), waits);
}

/// The function the cell holds, or null before the first drawing of its block gave it one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_heard(at: i64, cell: i64) -> *const Header {
    // SAFETY: compiled code names only blocks it draws.
    let Cell::Handler(number) = unsafe { block(at) }.cells[cell as usize] else {
        return std::ptr::null();
    };

    HANDLERS.with_borrow(|handlers| match &handlers.held[number as usize] {
        Some(handler) => handler.run.object_pointer().as_ptr(),
        None => std::ptr::null(),
    })
}

/// As [`sharp_page_listen`], with a function no one else holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hear(
    at: i64,
    cell: i64,
    node: i64,
    event: ManuallyDrop<Text>,
    run: Reference,
    waits: bool,
) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    if let Some(number) = kept(&mut block.cells[cell as usize], Handler { run, waits }) {
        // SAFETY: the browser reads the name before the call returns.
        unsafe { listen(node, event.as_ptr(), event.len(), number) };
    }
}

/// Keeps the handler in the cell, and gives its number where the cell held none.
fn kept(held: &mut Cell, handler: Handler) -> Option<u32> {
    if let Cell::Handler(number) = held {
        let before = HANDLERS.with_borrow_mut(|handlers| handlers.held[*number as usize].replace(handler));
        drop(before);
        return None;
    }
    let number = HANDLERS.with_borrow_mut(|handlers| handlers.add(handler));
    *held = Cell::Handler(number);

    Some(number)
}

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Makes the node the place of a package's component.
    fn tag(node: u32, name: *const u8, length: usize);
    /// Gives the component at the node a value under the name, or a function that runs the handler of a number.
    fn give(node: u32, name: *const u8, name_length: usize, value: *const u8, length: usize);
    fn hear(node: u32, name: *const u8, length: usize, handler: u32);
}

/// Makes the node the place of the component `name` of a package, the first time its block is drawn.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_tag(at: i64, cell: i64, node: i64, name: ManuallyDrop<Text>) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    if matches!(held, Cell::Empty) {
        // SAFETY: the browser reads the name before the call returns.
        unsafe { tag(node, name.as_ptr(), name.len()) };
        *held = Cell::Flag(true);
    }
}

/// Gives the component at the node the value under the name, where it is another than before.
///
/// # Safety
///
/// `value` is a slot that holds a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_js_give(at: i64, cell: i64, node: i64, name: ManuallyDrop<Text>, value: *const Slot) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    let held = &mut block.cells[cell as usize];
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });
    let mut written = Vec::new();
    crate::script::written(&value, &mut written);
    if !matches!(held, Cell::Given(shown, _) if *shown == written) {
        // SAFETY: the browser reads both before the call returns.
        unsafe { give(node, name.as_ptr(), name.len(), written.as_ptr(), written.len()) };
        *held = Cell::Given(written, value);
    }
}

/// What a function of the page's drew for JavaScript, which stands where a component of a package puts it.
struct Part {
    /// The place of the node the part's block goes before, which is the number JavaScript knows the part by.
    end: u32,
    block: Box<Block>,
    draw: Option<Reference>,
}

/// What [`sharp_page_forget`] finds in the number of a part.
const PART: u32 = 1 << 31;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Makes the element a part stands in, as what the function that runs now gives, and gives the place of its end.
    safe fn part() -> u32;
}

/// Starts a part, and gives its block.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_part() -> i64 {
    let end = part();
    let mut made = Part { end, block: Box::new(Block::new(end)), draw: None };
    let number = numbered(&mut made.block);
    PARTS.with_borrow_mut(|parts| parts.push(made));

    number
}

/// Draws the part that was started last, whose block `at` is, now and with each drawing of the page.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_draw(at: i64, draw: ManuallyDrop<Reference>) {
    // It was started right before.
    PARTS.with_borrow_mut(|parts| {
        if let Some(part) = parts.last_mut() {
            part.draw = Some(Reference::clone(&draw));
        }
    });
    run(&draw, false);
    sharp_page_place(at);
}

/// Draws what stands in the components of packages again.
fn redraw_parts() {
    let drawn = PARTS.with_borrow_mut(|parts| {
        let drawn = parts.iter_mut().map(|part| (numbered(&mut part.block), part.draw.clone()));

        drawn.collect::<Vec<_>>()
    });
    for (block, draw) in drawn {
        if let Some(draw) = draw {
            run(&draw, false);
            sharp_page_place(block);
        }
    }
}

/// Gives the component at the node a function that runs `run`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_hear(
    at: i64,
    cell: i64,
    node: i64,
    name: ManuallyDrop<Text>,
    run: ManuallyDrop<Reference>,
    waits: bool,
) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let node = block.node(node);
    if let Some(number) = kept(&mut block.cells[cell as usize], Handler { run: Reference::clone(&run), waits }) {
        // SAFETY: the browser reads the name before the call returns.
        unsafe { hear(node, name.as_ptr(), name.len(), number) };
    }
}

/// Keeps a function that JavaScript may run at any time, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_js_function(run: ManuallyDrop<Reference>, waits: bool) -> i64 {
    HANDLERS.with_borrow_mut(|handlers| handlers.add(Handler { run: Reference::clone(&run), waits })).into()
}

/// Forgets a function [`sharp_js_function`] kept, or a part, which JavaScript can't reach any more.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_forget(number: u32) {
    if number & PART != 0 {
        let gone = PARTS.with_borrow_mut(|parts| {
            let place = parts.iter().position(|part| part.end == number & !PART)?;

            Some(parts.swap_remove(place))
        });
        if let Some(part) = gone {
            part.block.close(true);
        }
        return;
    }
    let held = HANDLERS.with_borrow_mut(|handlers| handlers.take(number));
    drop(held);
}

/// Runs a function JavaScript calls, without a drawing after it: see `answers` of packages.js.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_call(number: u32) {
    let handler = HANDLERS.with_borrow(|handlers| handlers.held.get(number as usize).cloned().flatten());
    if let Some(handler) = handler {
        run(&handler.run, handler.waits);
    }
}

/// The block `branch` at the place, which takes the place of another one. A `branch` below 0 leaves it empty.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_branch(at: i64, cell: i64, node: i64, branch: i64) -> i64 {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let end = block.node(node);
    let held = &mut block.cells[cell as usize];
    if let Cell::Branch(shown, inside) = held {
        if *shown == branch {
            return numbered(inside);
        }
        let Cell::Branch(_, gone) = std::mem::replace(held, Cell::Empty) else { return 0 };
        gone.close(true);
    }
    if branch < 0 {
        return 0;
    }
    *held = Cell::Branch(branch, Box::new(Block::new(end)));
    let Cell::Branch(_, inside) = held else { return 0 };

    numbered(inside)
}

/// Puts a block that was opened now in its place, once all in it is drawn.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_place(at: i64) {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    if block.from != NOWHERE && block.is_open() {
        gather(block.nodes);
        place(block.from);
        block.from = NOWHERE;
    }
}

/// The object of the component at the place, or null where it is not made yet.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_held(at: i64, cell: i64) -> Words {
    // SAFETY: compiled code names only blocks it draws.
    match unsafe { block(at) }.cells.get(cell as usize) {
        Some(Cell::Held(held)) => Words::new(Mixed::Object(held.clone())),
        _ => Words::new(Mixed::Null),
    }
}

/// The object at the place among those every page of the tab shares, or null past the last one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_shared(at: i64) -> Words {
    SHARED.with_borrow(|shared| match shared.get(at as usize) {
        Some(held) => Words::new(Mixed::Object(held.clone())),
        None => Words::new(Mixed::Null),
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_share(held: ManuallyDrop<Reference>) {
    SHARED.with_borrow_mut(|shared| shared.push(Reference::clone(&held)));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_hold(at: i64, cell: i64, held: ManuallyDrop<Reference>) {
    // SAFETY: compiled code names only blocks it draws.
    unsafe { block(at) }.cells[cell as usize] = Cell::Held(Reference::clone(&held));
}

/// Starts a drawing of the rows at the place.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rows(at: i64, cell: i64, node: i64) -> i64 {
    // SAFETY: compiled code names only blocks it draws.
    let block = unsafe { block(at) };
    let end = block.node(node);
    let held = &mut block.cells[cell as usize];
    if matches!(held, Cell::Empty) {
        *held = Cell::Rows(Box::new(Rows {
            end,
            rows: Vec::new(),
            before: Vec::new(),
            next: 0,
            places: HashMap::default(),
            found: false,
            left: 0,
            open: false,
        }));
    }
    let Cell::Rows(rows) = held else { return 0 };
    // What threw in the drawing before this one left some rows drawn and others not, so all are made again.
    if std::mem::replace(&mut rows.open, true) {
        for row in rows.before.drain(..).flatten().chain(rows.rows.drain(..)) {
            row.block.close(true);
        }
    }
    let drawn = std::mem::take(&mut rows.rows);
    rows.rows.reserve(drawn.len());
    rows.left = drawn.len();
    rows.before.clear();
    rows.before.extend(drawn.into_iter().map(Some));
    rows.next = 0;
    rows.found = false;
    rows.places.clear();

    std::ptr::from_mut::<Rows>(rows).expose_provenance() as i64
}

impl Rows {
    /// The row of the key, which was drawn before or is new.
    #[inline]
    fn row(&mut self, is: impl Fn(&RowKey) -> bool, key: impl FnOnce() -> RowKey) -> i64 {
        let there = |row: &Option<Row>| row.as_ref().is_some_and(|row| is(&row.key));
        let mut place = self.next;
        // Nothing moved, or the one row before this one is gone.
        if !self.before.get(place).is_some_and(there) {
            place += 1;
        }
        let row = if self.before.get(place).is_some_and(there) {
            self.next = place + 1;
            self.again(place)
        } else if self.left == 0 {
            Row { key: key(), place: NEW, block: Box::new(Block::new(self.end)) }
        } else {
            let key = key();
            match self.place_of(&key) {
                Some(place) => {
                    self.next = place + 1;
                    self.again(place)
                }
                None => Row { key, place: NEW, block: Box::new(Block::new(self.end)) },
            }
        };
        self.rows.push(row);

        self.rows.last_mut().map_or(0, |row| numbered(&mut row.block))
    }

    fn again(&mut self, place: usize) -> Row {
        self.left -= 1;
        let mut row = self.before[place].take().unwrap_or_else(|| std::process::abort());
        row.place = place as u32;

        row
    }

    #[inline(never)]
    fn place_of(&mut self, key: &RowKey) -> Option<usize> {
        if !self.found {
            self.found = true;
            let left = self.before.iter().enumerate();
            let left = left.filter_map(|(place, row)| row.as_ref().map(|row| (row.key.clone(), place as u32)));
            self.places.extend(left);
        }
        let place = *self.places.get(key)? as usize;

        // A key two rows have is drawn once from each.
        self.before[place].is_some().then_some(place)
    }

    /// Takes the rows this drawing left out of the page, and puts the new and the moved ones in their places.
    fn end(&mut self) {
        self.open = false;
        if self.left > 0 {
            let whole = self.left == self.before.len();
            if whole && let Some(Some(first)) = self.before.first() {
                clear(first.block.nodes, self.end);
            }
            for row in self.before.drain(..).flatten() {
                row.block.close(!whole);
            }
        }
        self.before.clear();
        // The server sent rows only for the first drawing, each in its place.
        for (at, row) in self.rows.iter_mut().enumerate() {
            if row.place == NEW && row.block.from == NOWHERE {
                row.place = at as u32;
            }
        }
        let mut highest = None;
        let in_order = self.rows.iter().all(|row| {
            let goes_on = row.place != NEW && highest.is_none_or(|highest| row.place > highest);
            highest = Some(row.place);
            goes_on
        });
        if in_order {
            return;
        }
        let stays = self.staying();
        // Each run of rows that are new or move goes before the row after it, from the last to the first.
        let mut before = self.end;
        let mut end = self.rows.len();
        while end > 0 {
            if stays[end - 1] {
                before = self.rows[end - 1].block.nodes;
                end -= 1;
                continue;
            }
            let mut start = end;
            while start > 0 && !stays[start - 1] {
                start -= 1;
            }
            for row in &mut self.rows[start..end] {
                gather(row.block.nodes);
                row.block.from = NOWHERE;
            }
            place(before);
            if let Some(row) = self.rows.get(start) {
                before = row.block.nodes;
            }
            end = start;
        }
    }

    /// The most rows that are in order as they stand, so each other one moves: the longest increasing subsequence.
    fn staying(&self) -> Vec<bool> {
        let mut stays = vec![false; self.rows.len()];
        // The place in `rows` of the last row of the best run of each length, and the row before each one in its run.
        let mut ends: Vec<u32> = Vec::new();
        let mut earlier = vec![NEW; self.rows.len()];
        for (at, row) in self.rows.iter().enumerate() {
            if row.place == NEW {
                continue;
            }
            let length = ends.partition_point(|&end| self.rows[end as usize].place < row.place);
            if let Some(before) = length.checked_sub(1) {
                earlier[at] = ends[before];
            }
            if length == ends.len() {
                ends.push(at as u32);
            } else {
                ends[length] = at as u32;
            }
        }
        let mut at = ends.last().copied().unwrap_or(NEW);
        while at != NEW {
            stays[at as usize] = true;
            at = earlier[at as usize];
        }

        stays
    }
}

/// The rows compiled code names by the number [`sharp_page_rows`] gave it.
///
/// # Safety
///
/// Their drawing has not ended.
unsafe fn rows<'rows>(number: i64) -> &'rows mut Rows {
    // SAFETY: the caller's contract above.
    unsafe { &mut *std::ptr::with_exposed_provenance_mut(number as usize) }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row_int(number: i64, key: i64) -> i64 {
    // SAFETY: compiled code names only rows it draws.
    unsafe { rows(number) }.row(|held| matches!(held, RowKey::Int(held) if *held == key), || RowKey::Int(key))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_row_text(number: i64, key: ManuallyDrop<Text>) -> i64 {
    let is = |held: &RowKey| matches!(held, RowKey::Text(held) if **held == **key);

    // SAFETY: compiled code names only rows it draws.
    unsafe { rows(number) }.row(is, || RowKey::Text(key.to_vec()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rows_end(number: i64) {
    // SAFETY: compiled code names only rows it draws.
    unsafe { rows(number) }.end();
}

/// A call that waits, and the chain that holds what it entered.
struct Task {
    call: Reference,
    chain: i64,
    /// Whether it only reads what the page shows.
    reads: bool,
    sent: bool,
}

/// The entries of an object's table before its methods.
const ENTRIES: usize = 7;

/// An `Async`, as compiled code lays it out, up to what it gave.
#[repr(C)]
struct Async {
    header: [u32; 3],
    frame: *const Frame,
    ran: u8,
    thrown: Option<NonNull<Header>>,
}

/// The start of a coroutine's frame, as LLVM lays it out. What goes on with it is null at its end.
#[repr(C)]
struct Frame {
    resume: Option<unsafe extern "C" fn(*const Self)>,
}

#[repr(C)]
struct Given {
    value: Option<Reference>,
    thrown: Option<Reference>,
}

/// The function of a function value.
fn code(function: &Reference) -> *const c_void {
    // SAFETY: a function value of compiled code is an object whose one method runs it.
    unsafe {
        let table = function.object().cast::<*const *const c_void>().add(2).read();
        table.add(ENTRIES).read()
    }
}

fn report(thrown: Option<Reference>) {
    if let Some(thrown) = thrown {
        // SAFETY: what compiled code throws is an exception object.
        let told = unsafe { throw::describe(&thrown) };
        crate::console::say(told.as_bytes(), 1);
    }
}

/// Runs a function that takes nothing, and goes on with what it waits for in later turns.
fn run(function: &Reference, waits: bool) {
    start(function, waits, false);
}

fn start(function: &Reference, waits: bool, reads: bool) {
    let code = code(function);
    if !waits {
        // SAFETY: the front end gives a function that gives nothing here, which takes its own object alone.
        let code: unsafe extern "C" fn(*const c_void) -> Option<Reference> = unsafe { std::mem::transmute(code) };
        // SAFETY: as above.
        return report(unsafe { code(function.object().cast()) });
    }
    // SAFETY: the front end gives a function that gives an `Async` here, which takes its own object alone.
    let code: unsafe extern "C" fn(*const c_void) -> Given = unsafe { std::mem::transmute(code) };
    // SAFETY: as above.
    let Given { value, thrown } = unsafe { code(function.object().cast()) };
    report(thrown);
    if let Some(call) = value {
        goes_on(Task { call, chain: crate::owners::new_chain(), reads, sent: false });
    }
}

/// Runs the call to its next wait, and keeps it for the next turn unless it ended.
fn goes_on(mut task: Task) {
    let before = crate::owners::sharp_chain_run(task.chain);
    let called = CALLED.replace(false);
    let ended = resumed(&task.call);
    task.sent |= CALLED.replace(called);
    crate::owners::sharp_chain_run(before);
    if ended {
        CHANGES.set(CHANGES.get() + u32::from(task.sent && !task.reads));
    } else {
        TASKS.with_borrow_mut(|tasks| tasks.push(task));
    }
}

/// Runs the call to its next wait, and says whether it ended.
fn resumed(call: &Reference) -> bool {
    let held = call.object().cast_mut().cast::<Async>();
    // SAFETY: the task is an `Async` that no other code runs now.
    unsafe {
        (*held).ran = 1;
        let frame = (*held).frame;
        if let Some(resume) = (*frame).resume {
            resume(frame);
        }
        if (*frame).resume.is_some() {
            return false;
        }
        report((*held).thrown.map(|thrown| Reference::hold(thrown)));
    }

    true
}

/// Starts what reads a value the page shows.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_read(function: ManuallyDrop<Reference>, waits: bool) {
    start(&function, waits, true);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_changes() -> i64 {
    CHANGES.get().into()
}

/// Draws the page with `draw` now and after each event, into the page the server sent or an empty one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_run(draw: ManuallyDrop<Reference>) {
    let before = ROOT.replace(Box::into_raw(Box::new(Block::new(0))));
    if !before.is_null() {
        // SAFETY: the page before this one made it so, and nothing draws it any more.
        unsafe { Box::from_raw(before) }.close(false);
    }
    // What the page before this one waits for changes only that page.
    drop(TASKS.take());
    for part in PARTS.take() {
        part.block.close(false);
    }
    DRAW.set(Some(Reference::clone(&draw)));
    SOONEST.set(f64::INFINITY);
    redraw();
    sharp_page_place(0);
    wake_soonest();
}

fn redraw() {
    let draw = DRAW.with_borrow(Option::clone);
    if let Some(draw) = draw {
        run(&draw, false);
    }
    redraw_parts();
}

/// Goes on with what waits, draws the page again, and asks the browser for the next turn a wait needs.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_turn() {
    SOONEST.set(f64::INFINITY);
    let waiting = TASKS.take();
    for task in waiting {
        goes_on(task);
    }
    redraw();
    wake_soonest();
}

fn wake_soonest() {
    if SOONEST.get() < f64::INFINITY {
        wake((SOONEST.get() - crate::clock::milliseconds()).max(0.0));
    }
}

/// Runs the function of an event, then a turn.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_event(number: u32) {
    let handler = HANDLERS.with_borrow(|handlers| handlers.held.get(number as usize).cloned().flatten());
    if let Some(handler) = handler {
        run(&handler.run, handler.waits);
    }
    sharp_page_turn();
}

/// The time so many nanoseconds from now.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_until(nanoseconds: i64) -> i64 {
    crate::clock::hrtime().saturating_add(nanoseconds)
}

/// Whether the time has come, and otherwise keeps it, for the next turn to be by it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_over(time: i64) -> bool {
    let over = crate::clock::hrtime() >= time;
    if !over {
        SOONEST.set(SOONEST.get().min(time as f64 / 1_000_000.0));
    }

    over
}

/// The browser never waits for a call that waits: only an `async` function awaits one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait() {
    crate::console::end("error: the page can't wait here");
}

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// How many bytes what the event holds under the name takes, which the browser keeps for `read`.
    fn event(name: *const u8, length: usize) -> usize;
    fn read(into: *mut u8);
}

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    fn refuse(problems: *const u8, length: usize);
    fn go(url: *const u8, length: usize, replace: bool);
}

/// Opens another page, once the event that runs now ends.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_go(url: ManuallyDrop<Text>, replace: bool) {
    // SAFETY: the browser reads the text before the call returns.
    unsafe { go(url.as_ptr(), url.len(), replace) };
}

/// Says at the fields of the form that was sent what is wrong with each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_refuse(problems: ManuallyDrop<Text>) {
    // SAFETY: the browser reads the text before the call returns.
    unsafe { refuse(problems.as_ptr(), problems.len()) };
}

/// What the event that runs now holds: `value`, the text of its element, or another property of either by its name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_event_text(name: ManuallyDrop<Text>) -> Text {
    // SAFETY: the browser reads the name before the call returns.
    let length = unsafe { event(name.as_ptr(), name.len()) };
    let mut held = Vec::with_capacity(length);
    // SAFETY: the browser writes the bytes it counted.
    unsafe {
        read(held.as_mut_ptr());
        held.set_len(length);
    }

    Text::new(held)
}

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Sends what is given to the address, and calls [`sharp_page_answered`] with the number once the answer came, which is
    /// before this returns for one the page was sent with.
    fn send(number: u32, address: *const u8, address_length: usize, given: *const u8, length: usize);
}

/// What the server answered a call, or nothing before it did.
struct Answer {
    status: i64,
    text: Text,
}

thread_local! {
    /// The answers no call took yet, each with the number of its call.
    static ANSWERS: RefCell<Vec<(u32, Answer)>> = const { RefCell::new(Vec::new()) };
    static CALLS: Kept<u32> = const { Kept::new(0) };
}

/// Sends a call to the server, and gives its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_fetch(address: ManuallyDrop<Text>, given: ManuallyDrop<Text>) -> i64 {
    let number = CALLS.get() + 1;
    CALLS.set(number);
    CALLED.set(true);
    // SAFETY: the browser reads both texts before the call returns.
    unsafe { send(number, address.as_ptr(), address.len(), given.as_ptr(), given.len()) };

    number.into()
}

/// Takes the answer of a call, whose text the browser wrote at a place [`crate::memory::sharp_page_room`] gave it.
///
/// # Safety
///
/// `text` is such a place with `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_page_answered(number: u32, status: u32, text: *mut u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = Text::new(unsafe { Vec::from_raw_parts(text, length, length) });
    ANSWERS.with_borrow_mut(|answers| answers.push((number, Answer { status: status.into(), text })));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_fetched(number: i64) -> bool {
    ANSWERS.with_borrow(|answers| answers.iter().any(|(held, _)| *held == number as u32))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_status(number: i64) -> i64 {
    ANSWERS.with_borrow(|answers| {
        answers.iter().find(|(held, _)| *held == number as u32).map_or(0, |(_, answer)| answer.status)
    })
}

/// The text of the answer, which goes with it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_answer(number: i64) -> Text {
    let answer = ANSWERS.with_borrow_mut(|answers| {
        let place = answers.iter().position(|(held, _)| *held == number as u32)?;

        Some(answers.swap_remove(place).1.text)
    });

    answer.unwrap_or_else(|| Text::new(Vec::new()))
}
