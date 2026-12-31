//! Walks the stack of a native program by the rules its executable holds for each function, as DWARF's call frame
//! information writes them. A trace asks nothing else of the stack, so this takes the place of all of libunwind.
//!
//! A program this runtime is linked into never moves the stack by those rules: what a runtime function can't go on from
//! ends the program.

use std::arch::asm;

/// A register, as DWARF counts those of x86-64.
type Register = usize;

/// How many of them the walk keeps, the last of them the address the call returns to.
const REGISTERS: usize = 17;
const RETURN: Register = 16;
const STACK: Register = 7;

/// What the headers of an executable say of one part of it.
#[repr(C)]
struct Segment {
    kind: u32,
    flags: u32,
    offset: u64,
    address: usize,
    physical: usize,
    held: u64,
    size: u64,
    align: u64,
}

/// The start of an executable, as far as it says where its [`Segment`]s are.
#[repr(C)]
struct Executable {
    names: [u8; 32],
    segments: u64,
    sections: u64,
    flags: u32,
    size: u16,
    segment_size: u16,
    segment_count: u16,
}

/// The kind of the segment with the table of all functions that have rules.
const RULES: u32 = 0x6474_E550;

unsafe extern "C" {
    /// Where the linker lays the executable's start.
    #[link_name = "__ehdr_start"]
    static EXECUTABLE: Executable;
}

/// The start of that table, with the encodings of its fields, which the linker always writes as these.
#[repr(C)]
struct Table {
    version: u8,
    start_encoding: u8,
    count_encoding: u8,
    row_encoding: u8,
    start: i32,
    count: u32,
}

/// Where a function starts and where its rules are, from the start of the table.
#[repr(C)]
#[derive(Clone, Copy)]
struct Row {
    function: i32,
    rules: i32,
}

/// Bytes of the rules, read one after another.
#[derive(Clone, Copy)]
struct Reader {
    at: *const u8,
    end: *const u8,
}

impl Reader {
    fn is_done(self) -> bool {
        self.at >= self.end
    }

    fn take<T>(&mut self) -> T
    where
        T: Copy,
    {
        // SAFETY: the linker wrote the rules, and each field is read as the format has it.
        let value = unsafe { self.at.cast::<T>().read_unaligned() };
        self.skip(size_of::<T>());

        value
    }

    fn skip(&mut self, bytes: usize) {
        self.at = self.at.wrapping_add(bytes);
    }

    /// A number of seven bits a byte, the lowest first.
    fn number(&mut self) -> usize {
        self.bits().0
    }

    fn signed(&mut self) -> isize {
        let (value, width) = self.bits();
        let unused = usize::BITS.saturating_sub(width);

        (value << unused).cast_signed() >> unused
    }

    fn bits(&mut self) -> (usize, u32) {
        let (mut value, mut width) = (0, 0);
        loop {
            let byte: u8 = self.take();
            value |= usize::from(byte & 0x7F).wrapping_shl(width);
            width += 7;
            if byte < 0x80 {
                return (value, width);
            }
        }
    }
}

/// Where the caller's registers are, at one place of a function.
#[derive(Clone, Copy)]
struct Places {
    /// The register and the number that add up to where the caller's stack ends.
    from: Register,
    more: isize,
    /// Where each register is kept, from there.
    kept: [Option<isize>; REGISTERS],
}

/// How many times the rules of a function may set places aside within each other.
const ASIDE: usize = 4;

/// What all rules of a function share.
struct Shared {
    code: usize,
    data: isize,
    has_more: bool,
    rules: Reader,
}

impl Shared {
    fn of(mut reader: Reader) -> Option<Self> {
        let length: u32 = reader.take();
        reader.end = reader.at.wrapping_add(length as usize);
        let (_id, _version): (u32, u8) = (reader.take(), reader.take());
        let mut has_more = false;
        loop {
            match reader.take::<u8>() {
                0 => break,
                b'z' => has_more = true,
                b'R' | b'P' | b'L' => {}
                // A frame a signal made, whose code is no call.
                _ => return None,
            }
        }
        let (code, data, _return) = (reader.number(), reader.signed(), reader.number());
        if has_more {
            let more = reader.number();
            reader.skip(more);
        }

        Some(Self { code, data, has_more, rules: reader })
    }
}

/// Follows the rules up to `address`, whose function starts at `function`. Gives none for one this does not know, which
/// no compiler writes for a function.
fn follow(places: &mut Places, first: &Places, shared: &Shared, function: usize, address: usize) -> Option<()> {
    let mut reader = shared.rules;
    let mut at = function;
    let (mut aside, mut held) = ([*places; ASIDE], 0);
    while !reader.is_done() {
        let rule: u8 = reader.take();
        let low = usize::from(rule & 0x3F);
        match (rule >> 6, rule) {
            (1, _) => at += low * shared.code,
            (2, _) => *places.kept.get_mut(low)? = Some(reader.number().cast_signed() * shared.data),
            (3, _) => *places.kept.get_mut(low)? = *first.kept.get(low)?,
            (_, 0x00) => {}
            (_, 0x02) => at += usize::from(reader.take::<u8>()) * shared.code,
            (_, 0x03) => at += usize::from(reader.take::<u16>()) * shared.code,
            (_, 0x04) => at += reader.take::<u32>() as usize * shared.code,
            (_, 0x05) => {
                let register = reader.number();
                *places.kept.get_mut(register)? = Some(reader.number().cast_signed() * shared.data);
            }
            (_, 0x06) => {
                let register = reader.number();
                *places.kept.get_mut(register)? = *first.kept.get(register)?;
            }
            (_, 0x07 | 0x08) => *places.kept.get_mut(reader.number())? = None,
            (_, 0x0A) => {
                *aside.get_mut(held)? = *places;
                held += 1;
            }
            (_, 0x0B) => {
                held = held.checked_sub(1)?;
                *places = aside[held];
            }
            (_, 0x0C) => (places.from, places.more) = (reader.number(), reader.number().cast_signed()),
            (_, 0x0D) => places.from = reader.number(),
            (_, 0x0E) => places.more = reader.number().cast_signed(),
            (_, 0x11) => {
                let register = reader.number();
                *places.kept.get_mut(register)? = Some(reader.signed() * shared.data);
            }
            (_, 0x12) => (places.from, places.more) = (reader.number(), reader.signed() * shared.data),
            (_, 0x13) => places.more = reader.signed() * shared.data,
            // How many bytes of arguments lie on the stack, which only what moves the stack needs.
            (_, 0x2E) => _ = reader.number(),
            _ => return None,
        }
        // The rules past a place say where the registers are from there on.
        if at > address {
            break;
        }
    }

    Some(())
}

/// The table of all functions with rules, sorted by where they start.
fn table() -> Option<(usize, &'static [Row])> {
    // SAFETY: the linker lays the executable's start there.
    let executable = unsafe { &EXECUTABLE };
    let start = std::ptr::from_ref(executable);
    let start = start.wrapping_byte_add(executable.segments as usize).cast::<Segment>();
    // SAFETY: the segments follow it, as many as it says.
    let segments = unsafe { std::slice::from_raw_parts(start, usize::from(executable.segment_count)) };
    let table = segments.iter().find(|segment| segment.kind == RULES)?.address;
    let start = std::ptr::with_exposed_provenance::<Table>(table);
    // SAFETY: the segment is this table.
    let head = unsafe { start.read() };
    if (head.version, head.count_encoding, head.row_encoding) != (1, 0x03, 0x3B) {
        return None;
    }
    // SAFETY: as many rows follow as the table says.
    let rows = unsafe { std::slice::from_raw_parts(start.wrapping_add(1).cast::<Row>(), head.count as usize) };

    Some((table, rows))
}

/// A call the stack is in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    /// Where it returns to, one past the call.
    pub returns: usize,
    /// Where the function with the call starts.
    pub function: usize,
}

/// The calls that the stack is in, the innermost first. The last is the one whose caller has no rules.
#[expect(clippy::inline_asm_x86_att_syntax, reason = "the C beside it is written in this one too")]
#[inline(never)]
pub(crate) fn frames(found: &mut dyn FnMut(Frame)) {
    let Some((table, rows)) = table() else {
        return;
    };
    let mut registers = [0usize; REGISTERS];
    // SAFETY: only what each of these holds here is read. The other registers are the callee's to change, so no rules
    // name them.
    unsafe {
        asm!(
            "movq %rbx, 24({0})",
            "movq %rbp, 48({0})",
            "movq %rsp, 56({0})",
            "movq %r12, 96({0})",
            "movq %r13, 104({0})",
            "movq %r14, 112({0})",
            "movq %r15, 120({0})",
            "leaq 0(%rip), {1}",
            "movq {1}, 128({0})",
            in(reg) registers.as_mut_ptr(),
            out(reg) _,
            options(att_syntax, nostack, preserves_flags),
        );
    }
    // Where a call returns to may be where another function starts, so a call is looked for by its own last byte.
    let mut is_call = false;
    loop {
        let address = registers[RETURN].wrapping_sub(usize::from(is_call));
        let after = rows.partition_point(|row| table.wrapping_add_signed(row.function as isize) <= address);
        let Some(row) = after.checked_sub(1).and_then(|at| rows.get(at)) else {
            return;
        };
        let function = table.wrapping_add_signed(row.function as isize);
        let Some(places) = places(table.wrapping_add_signed(row.rules as isize), function, address) else {
            return;
        };
        if is_call {
            found(Frame { returns: registers[RETURN], function });
        }
        let Some(from) = registers.get(places.from) else {
            return;
        };
        let end = from.wrapping_add_signed(places.more);
        if places.kept[RETURN].is_none() {
            return;
        }
        for (register, place) in registers.iter_mut().zip(places.kept) {
            if let Some(place) = place {
                // SAFETY: the function kept the register there, which the rules say.
                *register =
                    unsafe { std::ptr::with_exposed_provenance::<usize>(end.wrapping_add_signed(place)).read() };
            }
        }
        registers[STACK] = end;
        is_call = true;
    }
}

/// Where the caller's registers are at `address`, by the rules at `rules`, or none for a place they don't cover.
fn places(rules: usize, function: usize, address: usize) -> Option<Places> {
    let end = std::ptr::null::<u8>().wrapping_byte_sub(1);
    let mut reader = Reader { at: std::ptr::with_exposed_provenance(rules), end };
    let length: u32 = reader.take();
    reader.end = reader.at.wrapping_add(length as usize);
    let held = reader.at;
    let back: u32 = reader.take();
    let shared = Shared::of(Reader { at: held.wrapping_sub(back as usize), end })?;
    let (_start, size): (i32, u32) = (reader.take(), reader.take());
    if address - function >= size as usize {
        return None;
    }
    if shared.has_more {
        let more = reader.number();
        reader.skip(more);
    }
    let mut places = Places { from: 0, more: 0, kept: [None; REGISTERS] };
    let none = places;
    follow(&mut places, &none, &shared, 0, usize::MAX)?;
    let first = places;
    follow(&mut places, &first, &Shared { rules: reader, ..shared }, function, address)?;

    Some(places)
}
