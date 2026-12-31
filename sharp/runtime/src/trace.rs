//! The calls a program is in, read from the stack with the table its compiler writes, so a call costs nothing until
//! one asks.

use std::ffi::c_int;
use std::ffi::c_void;
use std::sync::OnceLock;

use crate::classes::fiber;

/// The table of a program, as compiled code lays it out: each function's code, and the source each part of it is of.
#[repr(C)]
pub struct Table {
    functions: *const Function,
    count: u64,
    sites: *const Site,
    sites_count: u64,
}

#[repr(C)]
struct Function {
    start: *const u8,
    length: u64,
    rows: *const Row,
    count: u64,
}

/// The code from `offset` to the next row is of the site, a site's index and 1, or of no listed function at 0.
#[repr(C)]
struct Row {
    offset: u64,
    site: u64,
}

/// A line of a function, and the site of the call it was inlined at.
#[repr(C)]
struct Site {
    name: *const u8,
    name_length: u64,
    file: *const u8,
    file_length: u64,
    line: u64,
    instance: u64,
    /// The outer site's index and 1, or 0 where the function was not inlined.
    outer: u64,
}

/// A function the program is in, and the line it is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Level {
    pub name: &'static [u8],
    pub file: &'static [u8],
    pub line: u64,
    pub instance: bool,
}

struct Traced {
    /// Each function's code, ordered by where it starts.
    functions: Vec<&'static Function>,
    sites: &'static [Site],
}

// SAFETY: the table is constant data of the executable.
unsafe impl Send for Traced {}
// SAFETY: as above.
unsafe impl Sync for Traced {}

static TRACED: OnceLock<Traced> = OnceLock::new();

/// Keeps the program's table, which `main` hands over before it runs anything.
///
/// # Safety
///
/// `table` is null, or points at a table whose parts live as long as the program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_trace_table(table: *const Table) {
    // SAFETY: the caller's contract above.
    let Some(table) = (unsafe { table.as_ref() }) else {
        return;
    };
    // SAFETY: the table holds `count` functions.
    let held = unsafe { std::slice::from_raw_parts(table.functions, table.count as usize) };
    let mut functions: Vec<_> = held.iter().collect();
    functions.sort_by_key(|function| function.start);
    // A program that lists no site has no array of them.
    let sites = if table.sites_count == 0 {
        &[]
    } else {
        // SAFETY: the table holds `sites_count` sites.
        unsafe { std::slice::from_raw_parts(table.sites, table.sites_count as usize) }
    };

    let _ = TRACED.set(Traced { functions, sites });
}

#[repr(C)]
struct Context {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn _Unwind_Backtrace(each: unsafe extern "C" fn(*mut Context, *mut c_void) -> c_int, passed: *mut c_void) -> c_int;
    fn _Unwind_GetIP(context: *mut Context) -> usize;
    fn _Unwind_FindEnclosingFunction(address: *mut c_void) -> *mut c_void;
    /// The program's own `main`.
    #[link_name = "main"]
    fn program_main();
}

/// `_URC_END_OF_STACK`, which ends a walk.
const END_OF_STACK: c_int = 5;

/// Calls `work` from a frame a walk of the stack finds a run of the interpreter by.
#[inline(never)]
pub(crate) fn entered(work: &mut dyn FnMut()) {
    work();
    // Code after the call keeps the frame on the stack while `work` runs.
    std::hint::black_box(&work);
}

unsafe extern "C" fn each(context: *mut Context, passed: *mut c_void) -> c_int {
    // SAFETY: `passed` is the list `levels` gives.
    let returns = unsafe { &mut *passed.cast::<Vec<usize>>() };
    // SAFETY: `context` is the frame the unwinder is at.
    let address = unsafe { _Unwind_GetIP(context) };
    returns.push(address);
    // Past `main` stands only the process's start, and past a fiber's first function only the start of its stack. Both
    // have no unwind table, so the unwinder would read every table of the program to look for one.
    // SAFETY: the unwinder answers for any address, with null for one of no function.
    let function =
        unsafe { _Unwind_FindEnclosingFunction(std::ptr::without_provenance_mut(address.saturating_sub(1))) };

    let first = [program_main as *const () as usize, fiber::run as *const () as usize];

    if first.contains(&function.addr()) { END_OF_STACK } else { 0 }
}

/// The functions of the program the thread is in, the innermost first, with `None` where a run of the interpreter
/// stands, or `None` in a program with no table.
#[must_use]
pub fn levels() -> Option<Vec<Option<Level>>> {
    let traced = TRACED.get()?;
    let mut returns: Vec<usize> = Vec::new();
    // SAFETY: `each` reads `passed` as the list it is.
    unsafe { _Unwind_Backtrace(each, (&raw mut returns).cast()) };

    let mut levels = Vec::new();
    for address in returns {
        // A frame holds where its call returns to, one past the call.
        let call = address.saturating_sub(1);
        // SAFETY: the unwinder answers for any address, with null for one of no function.
        let function = unsafe { _Unwind_FindEnclosingFunction(std::ptr::without_provenance_mut(call)) };
        if function.addr() == entered as *const () as usize {
            levels.push(None);
        }
        traced.at(call, &mut levels);
    }

    Some(levels)
}

impl Traced {
    /// Adds the levels of the code at `address`, the function inlined deepest first.
    fn at(&self, address: usize, levels: &mut Vec<Option<Level>>) {
        let after = self.functions.partition_point(|function| function.start as usize <= address);
        let Some(function) = after.checked_sub(1).and_then(|at| self.functions.get(at)) else {
            return;
        };
        let offset = (address - function.start as usize) as u64;
        if offset >= function.length {
            return;
        }
        // SAFETY: a function holds `count` rows.
        let rows = unsafe { std::slice::from_raw_parts(function.rows, function.count as usize) };
        let after = rows.partition_point(|row| row.offset <= offset);
        let mut next = after.checked_sub(1).and_then(|at| rows.get(at)).map(|row| row.site);
        while let Some(site) = next.and_then(|at| at.checked_sub(1)).and_then(|at| self.sites.get(at as usize)) {
            // SAFETY: a site's name points at its bytes, a constant of the executable.
            let name = unsafe { std::slice::from_raw_parts(site.name, site.name_length as usize) };
            // SAFETY: as its file does.
            let file = unsafe { std::slice::from_raw_parts(site.file, site.file_length as usize) };
            levels.push(Some(Level { name, file, line: site.line, instance: site.instance != 0 }));
            next = Some(site.outer);
        }
    }
}
