//! ext/pcre/php_pcre.c's `preg_match`, `preg_match_all`, `preg_replace`, `preg_split` and `preg_grep`, on PCRE2.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::ffi::CStr;
use std::ffi::c_int;
use std::ptr::NonNull;
use std::ptr::null;
use std::ptr::null_mut;
use std::rc::Rc;

use foldhash::fast::RandomState;

use crate::Warn;
use crate::ctype::is_alnum;
use crate::ctype::is_space;
use crate::value::Chars;

/// GCC's `__clear_cache`, which PCRE2's JIT calls once it has written code. No library a native program links on
/// aarch64 Linux holds it, so this is compiler-rt's.
///
/// # Safety
///
/// `start` to `end` is memory the caller owns.
#[cfg(all(target_arch = "aarch64", target_env = "musl"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __clear_cache(start: *const u8, end: *const u8) {
    let kind: u64;
    // SAFETY: Linux lets a program read `ctr_el0`.
    unsafe { std::arch::asm!("mrs {}, ctr_el0", out(reg) kind) };
    let data = 4_usize << ((kind >> 16) & 0xf);
    let instructions = 4_usize << (kind & 0xf);
    for line in (start.addr() & !(data - 1)..end.addr()).step_by(data) {
        // SAFETY: cleaning a line of the caller's memory changes nothing it holds.
        unsafe { std::arch::asm!("dc cvau, {}", in(reg) line) };
    }
    // SAFETY: a barrier.
    unsafe { std::arch::asm!("dsb ish") };
    for line in (start.addr() & !(instructions - 1)..end.addr()).step_by(instructions) {
        // SAFETY: as above.
        unsafe { std::arch::asm!("ic ivau, {}", in(reg) line) };
    }
    // SAFETY: barriers.
    unsafe { std::arch::asm!("dsb ish", "isb") };
}

/// What `preg_last_error()` answers after a `preg_match` that returned false.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PregError {
    Internal = 1,
    BacktrackLimit = 2,
    RecursionLimit = 3,
    BadUtf8 = 4,
    BadUtf8Offset = 5,
    JitStackLimit = 6,
}

/// PHP's `preg_last_error_msg` after a call that answered `error`.
#[must_use]
pub fn preg_last_error_msg(error: Option<PregError>) -> &'static str {
    match error {
        None => "No error",
        Some(PregError::Internal) => "Internal error",
        Some(PregError::BacktrackLimit) => "Backtrack limit exhausted",
        Some(PregError::RecursionLimit) => "Recursion limit exhausted",
        Some(PregError::BadUtf8) => "Malformed UTF-8 characters, possibly incorrectly encoded",
        Some(PregError::BadUtf8Offset) => "The offset did not correspond to the beginning of a valid UTF-8 code point",
        Some(PregError::JitStackLimit) => "JIT stack limit exhausted",
    }
}

thread_local! {
    static LAST_ERROR: Cell<Option<PregError>> = const { Cell::new(None) };
}

/// PHP's `preg_last_error`: why the last call that matched failed, or `None` where it didn't.
#[must_use]
pub fn preg_last_error() -> Option<PregError> {
    LAST_ERROR.get()
}

/// Keeps a call's error for [`preg_last_error`].
fn noted<T>(answer: Result<T, PregError>) -> Result<T, PregError> {
    LAST_ERROR.set(answer.as_ref().err().copied());

    answer
}

/// `preg_split`'s flag to leave out a piece that holds nothing.
pub const SPLIT_NO_EMPTY: i64 = 1;
/// `preg_split`'s flag to give what each group of a delimiter matched.
pub const SPLIT_DELIM_CAPTURE: i64 = 2;

/// What a match fills PHP's `$matches` with.
#[derive(Debug, PartialEq, Eq)]
pub struct Matches<'subject> {
    /// The whole match, then each group up to the last one that matched, in order.
    pub groups: Vec<Group<'subject>>,
    /// The name of the last `(*MARK)` passed, which `$matches["MARK"]` holds.
    pub mark: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Group<'subject> {
    /// The group's name, under which `$matches` holds it too, before its number. Where two groups share a name, an
    /// unmatched one leaves the name's earlier value.
    pub name: Option<Rc<[u8]>>,
    /// `None` for a group that didn't match, which `$matches` holds as an empty string.
    pub value: Option<&'subject [u8]>,
}

/// PHP's `preg_match` of `pattern`, delimiters and modifiers among it, against `subject`: the first match, or `None`.
///
/// # Errors
///
/// Returns the error where PHP returns false: a pattern that doesn't compile, which also warns, a subject that isn't
/// UTF-8 under the `u` modifier, or a match over PHP's limits.
pub fn preg_match<'subject>(
    pattern: &[u8],
    subject: &'subject [u8],
    warn: &mut Warn<'_>,
) -> Result<Option<Matches<'subject>>, PregError> {
    let regex = noted(cached("preg_match", pattern, warn))?;

    noted(MATCHER.with(|matcher| regex.matches(matcher, subject, warn)))
}

/// [`preg_match`] from the byte at `offset`, as `$offset` asks.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does, and for an `offset` past the subject's end.
pub fn preg_match_from<'subject>(
    pattern: &[u8],
    subject: &'subject (impl Chars + ?Sized),
    offset: usize,
    warn: &mut Warn<'_>,
) -> Result<Option<Matches<'subject>>, PregError> {
    let regex = noted(cached("preg_match", pattern, warn))?;
    if offset > subject.chars_bytes().len() {
        return noted(Err(PregError::Internal));
    }

    noted(MATCHER.with(|matcher| {
        let search = regex.search_from(matcher, subject, offset);
        // SAFETY: `search` holds this pattern's data, and runs its match against `subject`.
        let count = unsafe { search.run(offset, search.first) };
        // SAFETY: the match above filled the data from `subject`.
        unsafe { regex.found(search.data, count, subject.chars_bytes(), warn) }
    }))
}

/// [`preg_match_all`] from the byte at `offset`.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match_from`] does.
pub fn preg_match_all_from<'subject>(
    pattern: &[u8],
    subject: &'subject (impl Chars + ?Sized),
    offset: usize,
    warn: &mut Warn<'_>,
) -> Result<Vec<Matches<'subject>>, PregError> {
    let regex = noted(cached("preg_match_all", pattern, warn))?;
    if offset > subject.chars_bytes().len() {
        return noted(Err(PregError::Internal));
    }

    noted(MATCHER.with(|matcher| regex.all(regex.search_from(matcher, subject, offset), subject.chars_bytes(), offset)))
}

/// The name of each group of a pattern that compiles, the whole match among them, by its number.
#[must_use]
pub fn preg_groups(pattern: &[u8]) -> Vec<Option<Rc<[u8]>>> {
    let Ok(regex) = cached("preg_match", pattern, &mut |_| {}) else {
        return Vec::new();
    };

    (0..regex.groups).map(|number| regex.names.get(number).cloned().flatten()).collect()
}

/// PHP's `preg_match` with no `$matches`: whether `pattern` matches `subject`, with no list of what it matched.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does.
pub fn preg_test(pattern: &[u8], subject: &(impl Chars + ?Sized), warn: &mut Warn<'_>) -> Result<bool, PregError> {
    let regex = noted(cached("preg_match", pattern, warn))?;

    noted(MATCHER.with(|matcher| {
        let search = regex.search_from(matcher, subject, 0);
        // SAFETY: `search` holds this pattern's data, and runs its match against `subject`.
        match unsafe { search.run(0, search.first) } {
            ffi::ERROR_NOMATCH => Ok(false),
            count if count < 0 => Err(match_error(count)),
            _ => Ok(true),
        }
    }))
}

/// PHP's `preg_match_all` with `PREG_SET_ORDER`: each match of `pattern` in `subject`, with its groups.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does.
pub fn preg_match_all<'subject>(
    pattern: &[u8],
    subject: &'subject [u8],
    warn: &mut Warn<'_>,
) -> Result<Vec<Matches<'subject>>, PregError> {
    let regex = noted(cached("preg_match_all", pattern, warn))?;

    noted(MATCHER.with(|matcher| regex.all(regex.search(matcher, subject), subject, 0)))
}

/// One match of [`preg_each_match`], which stands in the thread's match data.
pub struct Found<'found> {
    subject: &'found [u8],
    offsets: &'found [usize],
    names: &'found [Option<Rc<[u8]>>],
    /// As [`Matches::mark`].
    pub mark: Option<Vec<u8>>,
}

impl<'found> Found<'found> {
    /// As [`Matches::groups`]: each one's name and what it matched.
    #[must_use]
    pub fn groups(&self) -> impl ExactSizeIterator<Item = (Option<&'found [u8]>, Option<&'found [u8]>)> {
        let (subject, names) = (self.subject, self.names);

        self.offsets.chunks_exact(2).enumerate().map(move |(number, pair)| {
            let name = names.get(number).and_then(Option::as_deref);

            (name, pair.first().zip(pair.last()).and_then(|(&start, &end)| subject.get(start..end)))
        })
    }

    /// Whether the pattern names a group.
    #[must_use]
    pub fn is_named(&self) -> bool {
        !self.names.is_empty()
    }
}

/// [`preg_match_all`], which gives `each` every match in turn and keeps none.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does. What `each` was given before it is no answer.
pub fn preg_each_match(
    pattern: &[u8],
    subject: &(impl Chars + ?Sized),
    warn: &mut Warn<'_>,
    mut each: impl FnMut(Found<'_>),
) -> Result<(), PregError> {
    let regex = noted(cached("preg_match_all", pattern, warn))?;
    let bytes = subject.chars_bytes();

    noted(MATCHER.with(|matcher| {
        regex.each_match(regex.search_from(matcher, subject, 0), (0, -1), |offsets, data| {
            // SAFETY: the data holds the match `offsets` came from.
            let mark = unsafe { mark_of(data) };
            each(Found { subject: bytes, offsets, names: &regex.names, mark });

            true
        })
    }))
}

/// What [`preg_grep`] answers: the subjects that matched, and the error that stopped it early.
pub type Grep<'subject> = (Vec<&'subject [u8]>, Option<PregError>);

/// PHP's `preg_grep`: the `subjects` that `pattern` matches, in order.
///
/// A match that fails stops there, and as PHP does the answer is what had matched before it, with its error.
///
/// # Errors
///
/// Returns the error where PHP returns false: a pattern that doesn't compile, which also warns.
pub fn preg_grep<'subject>(
    pattern: &[u8],
    subjects: &[&'subject [u8]],
    warn: &mut Warn<'_>,
) -> Result<Grep<'subject>, PregError> {
    let regex = noted(cached("preg_grep", pattern, warn))?;
    let found = MATCHER.with(|matcher| regex.grep(matcher, subjects));
    LAST_ERROR.set(found.1);

    Ok(found)
}

/// PHP's `preg_split` of `subject` at each match of `pattern`, with no limit and no flags.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does.
pub fn preg_split<'subject>(
    pattern: &[u8],
    subject: &'subject [u8],
    warn: &mut Warn<'_>,
) -> Result<Vec<&'subject [u8]>, PregError> {
    let regex = noted(cached("preg_split", pattern, warn))?;
    let mut pieces = Vec::new();
    noted(MATCHER.with(|matcher| regex.split(matcher, subject, (-1, 0), |piece| pieces.extend(piece))))?;

    Ok(pieces)
}

/// [`preg_split`] with PHP's `$limit` and `$flags`. A piece is `None` where it is a group that matched nothing.
///
/// # Errors
///
/// Returns the error where PHP returns false, as [`preg_match`] does.
pub fn preg_split_pieces<'subject>(
    pattern: &[u8],
    subject: &'subject [u8],
    limit: i64,
    flags: i64,
    warn: &mut Warn<'_>,
) -> Result<Vec<Option<&'subject [u8]>>, PregError> {
    let regex = noted(cached("preg_split", pattern, warn))?;
    let mut pieces = Vec::new();
    noted(MATCHER.with(|matcher| regex.split(matcher, subject, (limit, flags), |piece| pieces.push(piece))))?;

    Ok(pieces)
}

/// PHP's `preg_replace` of one pattern in one subject.
///
/// It answers `subject` with `replacement` for its first `limit` matches, or for every one where `limit` is below 0, and
/// the number replaced. `replacement` names a group as `\1`, `$1` or `${1}`.
///
/// # Errors
///
/// Returns the error where PHP returns null, as [`preg_match`] does where it returns false.
pub fn preg_replace(
    pattern: &[u8],
    replacement: &[u8],
    subject: &[u8],
    limit: i64,
    warn: &mut Warn<'_>,
) -> Result<(Vec<u8>, i64), PregError> {
    let regex = noted(cached("preg_replace", pattern, warn))?;

    noted(MATCHER.with(|matcher| regex.replace(matcher, replacement, subject, limit)))
}

/// PHP's `preg_replace_callback` of one pattern in one subject, as [`preg_replace`] answers. Its warnings name
/// `function`.
///
/// `replacement` gives what takes a match's place, and may match patterns itself. It answers `None` where it threw,
/// which ends the call with `Ok(None)`.
///
/// # Errors
///
/// Returns the error where PHP returns null, as [`preg_replace`] does.
pub fn preg_replace_callback<'subject>(
    pattern: &[u8],
    subject: &'subject [u8],
    limit: i64,
    (function, warn): (&str, &mut Warn<'_>),
    replacement: &mut dyn FnMut(Matches<'subject>) -> Option<Vec<u8>>,
) -> Result<Option<(Vec<u8>, i64)>, PregError> {
    let regex = noted(cached(function, pattern, warn))?;
    // The callback's own matches use the thread's match data, so this search has its own.
    let search = MATCHER.with(|matcher| regex.own_search(matcher, subject));
    let mut replaced = Vec::with_capacity(subject.len());
    let mut start = 0;
    let mut count = 0;
    let mut threw = false;
    let walked = regex.each_match(search, (0, limit), |offsets, data| {
        let &[from, to, ..] = offsets else {
            return false;
        };
        // SAFETY: the data holds the match `offsets` came from.
        let mark = unsafe { mark_of(data) };
        let matched = Matches { groups: regex.groups_of(offsets, subject), mark };
        replaced.extend_from_slice(&subject[start..from]);
        start = to;
        count += 1;
        match replacement(matched) {
            Some(replacement) => replaced.extend(replacement),
            None => threw = true,
        }

        !threw
    });
    noted(walked)?;
    if threw {
        return Ok(None);
    }
    replaced.extend_from_slice(&subject[start..]);

    Ok(Some((replaced, count)))
}

/// PHP's `PCRE_CACHE_SIZE`.
const CACHE_SIZE: usize = 4096;

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
    static MATCHER: Matcher = Matcher::new();
}

#[derive(Default)]
struct Cache {
    compiled: HashMap<Rc<[u8]>, Rc<Regex>, RandomState>,
    /// The patterns in the order they were compiled, so a full cache drops the oldest eighth, as PHP's does.
    oldest: VecDeque<Rc<[u8]>>,
}

/// The compiled `pattern`, whose warnings name `function`, the PHP function that reads it.
fn cached(function: &str, pattern: &[u8], warn: &mut Warn<'_>) -> Result<Rc<Regex>, PregError> {
    if let Some(regex) = CACHE.with_borrow(|cache| cache.compiled.get(pattern).cloned()) {
        return Ok(regex);
    }
    let regex = Rc::new(
        Regex::compile(pattern, &mut |warning| warn(&format!("{function}(): {warning}"))).ok_or(PregError::Internal)?,
    );
    CACHE.with_borrow_mut(|cache| {
        if cache.compiled.len() == CACHE_SIZE {
            for oldest in cache.oldest.drain(..CACHE_SIZE / 8) {
                cache.compiled.remove(&oldest);
            }
        }
        let key: Rc<[u8]> = pattern.into();
        cache.oldest.push_back(Rc::clone(&key));
        cache.compiled.insert(key, Rc::clone(&regex));
    });

    Ok(regex)
}

/// The pattern between `pattern`'s delimiters, and the options its modifiers set.
struct Parsed<'subject> {
    source: &'subject [u8],
    options: u32,
    extra_options: u32,
}

fn parse<'subject>(pattern: &'subject [u8], warn: &mut Warn<'_>) -> Option<Parsed<'subject>> {
    let mut at = pattern.iter().position(|&byte| !is_space(byte)).unwrap_or(pattern.len());
    let Some(&start) = pattern.get(at) else {
        warn("Empty regular expression");
        return None;
    };
    at += 1;
    if is_alnum(start) || start == b'\\' || start == 0 {
        warn("Delimiter must not be alphanumeric, backslash, or NUL byte");
        return None;
    }
    let end = match start {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        other => other,
    };
    let from = at;
    let mut depth = 1;
    while at < pattern.len() {
        let byte = pattern[at];
        if byte == b'\\' && at + 1 < pattern.len() {
            at += 1;
        } else if byte == end {
            depth -= 1;
            if depth == 0 {
                break;
            }
        } else if byte == start {
            depth += 1;
        }
        at += 1;
    }
    if at >= pattern.len() {
        let matching = if start == end { "" } else { "matching " };
        warn(&format!("No ending {matching}delimiter '{}' found", char::from(end)));
        return None;
    }
    let mut parsed = Parsed { source: &pattern[from..at], options: 0, extra_options: 0 };
    for &modifier in &pattern[at + 1..] {
        parsed.options |= match modifier {
            b'i' => ffi::CASELESS,
            b'm' => ffi::MULTILINE,
            b'n' => ffi::NO_AUTO_CAPTURE,
            b's' => ffi::DOTALL,
            b'x' => ffi::EXTENDED,
            b'A' => ffi::ANCHORED,
            b'D' => ffi::DOLLAR_ENDONLY,
            b'U' => ffi::UNGREEDY,
            b'u' => ffi::UTF | ffi::UCP | ffi::NEVER_BACKSLASH_C,
            b'J' => ffi::DUPNAMES,
            b'r' => {
                parsed.extra_options |= ffi::EXTRA_CASELESS_RESTRICT;
                0
            }
            b'S' | b'X' | b' ' | b'\n' | b'\r' => 0,
            0 => {
                warn("NUL byte is not a valid modifier");
                return None;
            }
            other => {
                warn(&format!("Unknown modifier '{}'", char::from(other)));
                return None;
            }
        };
    }

    Some(parsed)
}

struct Regex {
    code: NonNull<ffi::Code>,
    utf: bool,
    /// The number of groups, the whole match among them.
    groups: usize,
    /// Each group's name by its number, or empty when the pattern names none.
    names: Vec<Option<Rc<[u8]>>>,
    /// Whether the JIT compiled the pattern.
    jit: Cell<bool>,
    /// What PCRE2's interpreter may still read before the JIT compiles the pattern, as [`Search::is_short`] counts it.
    /// To compile one takes as long as to interpret it on a hundred short texts, and most patterns of a program that
    /// runs once meet a few.
    interprets: Cell<usize>,
}

/// What the interpreter may read for each pattern: about 30 short texts.
const INTERPRETS: usize = 4096;

/// The longest text the interpreter reads, and the most groups of a pattern it runs, so what the JIT's stack has no room
/// for is refused on the first match as on any later one.
const INTERPRETED: usize = 256;
const INTERPRETED_GROUPS: usize = 16;

impl Drop for Regex {
    fn drop(&mut self) {
        // SAFETY: `code` came from pcre2_compile and is freed once, here.
        unsafe { ffi::pcre2_code_free_8(self.code.as_ptr()) }
    }
}

impl Regex {
    fn compile(pattern: &[u8], warn: &mut Warn<'_>) -> Option<Self> {
        let parsed = parse(pattern, warn)?;
        let mut error: c_int = 0;
        let mut offset: usize = 0;
        // SAFETY: a null general context takes the default allocator.
        let context = unsafe { ffi::pcre2_compile_context_create_8(null_mut()) };
        // SAFETY: `context` is the one made above.
        unsafe { ffi::pcre2_set_compile_extra_options_8(context, parsed.extra_options) };
        // SAFETY: `source` is read for its length, and the two out-pointers are this function's.
        let code = unsafe {
            ffi::pcre2_compile_8(
                parsed.source.as_ptr(),
                parsed.source.len(),
                parsed.options,
                &raw mut error,
                &raw mut offset,
                context,
            )
        };
        // SAFETY: only that compile used `context`.
        unsafe { ffi::pcre2_compile_context_free_8(context) };
        let Some(code) = NonNull::new(code) else {
            let message = if error == ffi::ERROR_BACKSLASH_C_CALLER_DISABLED {
                "using \\C is incompatible with the 'u' modifier".to_owned()
            } else {
                error_message(error)
            };
            warn(&format!("Compilation failed: {message} at offset {offset}"));
            return None;
        };
        let mut regex = Self {
            code,
            utf: parsed.options & ffi::UTF != 0,
            groups: 0,
            names: Vec::new(),
            jit: Cell::new(false),
            interprets: Cell::new(INTERPRETS),
        };
        // A pattern can turn UTF on itself, with (*UTF), where \C would cut a character.
        if !regex.utf
            && regex.number(ffi::INFO_HASBACKSLASHC) != 0
            && regex.number(ffi::INFO_ALLOPTIONS) & ffi::UTF != 0
        {
            warn("Compilation failed: using \\C is incompatible with UTF-8 mode");
            return None;
        }
        regex.groups = regex.number(ffi::INFO_CAPTURECOUNT) as usize + 1;
        regex.names = regex.names();

        Some(regex)
    }

    /// Has the JIT compile the pattern. One it can't compile goes on in the interpreter.
    #[cold]
    fn compile_for_speed(&self) {
        self.interprets.set(0);
        // SAFETY: `code` is a compiled pattern, which this thread alone holds and no match reads now.
        self.jit.set(unsafe { ffi::pcre2_jit_compile_8(self.code.as_ptr(), ffi::JIT_COMPLETE) } == 0);
    }

    fn number(&self, what: u32) -> u32 {
        let mut value: u32 = 0;
        // SAFETY: each `what` this is called with answers a uint32_t.
        unsafe { ffi::pcre2_pattern_info_8(self.code.as_ptr(), what, (&raw mut value).cast()) };

        value
    }

    fn names(&self) -> Vec<Option<Rc<[u8]>>> {
        let count = self.number(ffi::INFO_NAMECOUNT) as usize;
        if count == 0 {
            return Vec::new();
        }
        let size = self.number(ffi::INFO_NAMEENTRYSIZE) as usize;
        let mut table: *const u8 = null();
        // SAFETY: the name table's answer is a pointer.
        unsafe { ffi::pcre2_pattern_info_8(self.code.as_ptr(), ffi::INFO_NAMETABLE, (&raw mut table).cast()) };
        // SAFETY: the name table holds `count` entries of `size` bytes, each a group's number in two bytes, high first,
        // then its name, ending in NUL, and it lives as long as the pattern.
        let entries = unsafe { std::slice::from_raw_parts(table, count * size) };
        let mut names = vec![None; self.groups];
        for entry in entries.chunks_exact(size) {
            if let [high, low, name @ ..] = entry
                && let Ok(name) = CStr::from_bytes_until_nul(name)
                && let Some(slot) = names.get_mut((usize::from(*high) << 8) | usize::from(*low))
            {
                *slot = Some(name.to_bytes().into());
            }
        }

        names
    }

    fn matches<'subject>(
        &self,
        matcher: &Matcher,
        subject: &'subject [u8],
        warn: &mut Warn<'_>,
    ) -> Result<Option<Matches<'subject>>, PregError> {
        let search = self.search(matcher, subject);
        // SAFETY: `search` holds this pattern's data, and runs its match against `subject`.
        let count = unsafe { search.run(0, self.options()) };
        // SAFETY: the match above filled the data from `subject`.
        unsafe { self.found(search.data, count, subject, warn) }
    }

    fn all<'subject>(
        &self,
        search: Search<'_>,
        subject: &'subject [u8],
        start: usize,
    ) -> Result<Vec<Matches<'subject>>, PregError> {
        let mut sets = Vec::new();
        self.each_match(search, (start, -1), |offsets, data| {
            // SAFETY: the data holds the match `offsets` came from.
            let mark = unsafe { mark_of(data) };
            sets.push(Matches { groups: self.groups_of(offsets, subject), mark });
            true
        })?;

        Ok(sets)
    }

    fn grep<'subject>(&self, matcher: &Matcher, subjects: &[&'subject [u8]]) -> Grep<'subject> {
        let mut kept = Vec::new();
        let mut search = self.search(matcher, b"");
        let options = self.options();
        for &subject in subjects {
            search.subject = subject;
            // SAFETY: `search` holds this pattern's data, and runs its match against `subject`.
            match unsafe { search.run(0, options) } {
                ffi::ERROR_NOMATCH => {}
                count if count < 0 => return (kept, Some(match_error(count))),
                _ => kept.push(subject),
            }
        }

        (kept, None)
    }

    /// The groups a match at `offsets` in `subject` holds.
    fn groups_of<'subject>(&self, offsets: &[usize], subject: &'subject [u8]) -> Vec<Group<'subject>> {
        offsets
            .chunks_exact(2)
            .enumerate()
            .map(|(number, pair)| Group {
                name: self.names.get(number).cloned().flatten(),
                // A group that didn't match holds PCRE2_UNSET, which no range of the subject reaches.
                value: match pair {
                    &[start, end] => subject.get(start..end),
                    _ => None,
                },
            })
            .collect()
    }

    /// The options of a search's first match, which checks a UTF subject.
    fn options(&self) -> u32 {
        if self.utf { 0 } else { ffi::NO_UTF_CHECK }
    }

    /// A search of `subject` from `offset`, whose first match checks nothing where the subject says it is UTF-8 and
    /// the search starts between two characters. A `string` is checked once, however often it is searched.
    fn search_from<'search>(
        &'search self,
        matcher: &Matcher,
        subject: &'search (impl Chars + ?Sized),
        offset: usize,
    ) -> Search<'search> {
        let mut search = self.search(matcher, subject.chars_bytes());
        if self.utf && subject.utf8().is_some_and(|text| text.is_char_boundary(offset)) {
            search.first = ffi::NO_UTF_CHECK;
        }

        search
    }

    /// A search of `subject`, in the thread's match data where it holds every group.
    fn search<'search>(&'search self, matcher: &Matcher, subject: &'search [u8]) -> Search<'search> {
        self.search_in(matcher, subject, self.groups > MATCHER_GROUPS)
    }

    /// A search of `subject` in match data of its own.
    fn own_search<'search>(&'search self, matcher: &Matcher, subject: &'search [u8]) -> Search<'search> {
        self.search_in(matcher, subject, true)
    }

    fn search_in<'search>(&'search self, matcher: &Matcher, subject: &'search [u8], owned: bool) -> Search<'search> {
        let data = if owned {
            // SAFETY: the data is made for this pattern, and freed when the search drops.
            unsafe { ffi::pcre2_match_data_create_from_pattern_8(self.code.as_ptr(), null_mut()) }
        } else {
            matcher.data
        };

        Search { regex: self, context: matcher.context, data, owned, subject, first: self.options() }
    }

    /// php_pcre_split_impl: gives `piece` the parts of `subject` between the matches, and the delimiters' groups where
    /// `flags` ask for them.
    fn split<'subject>(
        &self,
        matcher: &Matcher,
        subject: &'subject [u8],
        (limit, flags): (i64, i64),
        mut piece: impl FnMut(Option<&'subject [u8]>),
    ) -> Result<(), PregError> {
        let no_empty = flags & SPLIT_NO_EMPTY != 0;
        let mut left = if limit == 0 { -1 } else { limit };
        let mut last = 0;
        // A limit of 1, and one below -1, takes the whole subject with no match.
        if left == -1 || left > 1 {
            self.each_match(self.search(matcher, subject), (0, -1), |offsets, _| {
                let [from, to, groups @ ..] = offsets else {
                    return false;
                };
                let (from, to) = (*from, *to);
                if !no_empty || from != last {
                    piece(Some(subject.get(last..from).unwrap_or_default()));
                    if left != -1 {
                        left -= 1;
                    }
                }
                if flags & SPLIT_DELIM_CAPTURE != 0 {
                    for group in groups.chunks_exact(2) {
                        if let &[start, end] = group
                            && (!no_empty || start != end)
                        {
                            piece(subject.get(start..end));
                        }
                    }
                }
                last = to;

                left == -1 || left > 1
            })?;
        }
        if !no_empty || last < subject.len() {
            piece(Some(&subject[last..]));
        }

        Ok(())
    }

    /// php_pcre_replace_impl.
    fn replace(
        &self,
        matcher: &Matcher,
        replacement: &[u8],
        subject: &[u8],
        limit: i64,
    ) -> Result<(Vec<u8>, i64), PregError> {
        let mut replaced = Vec::with_capacity(subject.len());
        let mut start = 0;
        let mut count = 0;
        self.each_match(self.search(matcher, subject), (0, limit), |offsets, _| {
            if let &[from, to, ..] = offsets {
                replaced.extend_from_slice(&subject[start..from]);
                expand(replacement, subject, offsets, &mut replaced);
                start = to;
                count += 1;
            }
            true
        })?;
        replaced.extend_from_slice(&subject[start..]);

        Ok((replaced, count))
    }

    /// Gives `visit` the offsets of each match and its groups in turn, `limit` matches at most where it is 0 or more.
    fn each_match(
        &self,
        mut search: Search<'_>,
        (start, limit): (usize, i64),
        mut visit: impl FnMut(&[usize], *mut ffi::MatchData) -> bool,
    ) -> Result<(), PregError> {
        let subject = search.subject;
        let data = search.data;
        let mut left = u64::try_from(limit).unwrap_or(u64::MAX);
        let mut offset = start;
        let mut options = search.first;
        // With a limit of 0 PHP drops the first match's error with its match.
        let mut found = if left == 0 { None } else { search.find(offset, options)? };
        while let Some(offsets) = found
            && left > 0
        {
            left -= 1;
            let &[from, to, ..] = offsets else {
                break;
            };
            if !visit(offsets, data) {
                break;
            }
            offset = to;
            options = ffi::NO_UTF_CHECK;
            if to == from {
                if left == 0 {
                    break;
                }
                // As Perl's /g does: a match of nothing is tried again at the same place for a longer one, and then
                // from the next character.
                found = search.find(offset, options | ffi::NOTEMPTY_ATSTART | ffi::ANCHORED)?;
                if found.is_some() {
                    continue;
                }
                if offset >= subject.len() {
                    break;
                }
                offset += 1;
                while self.utf && subject.get(offset).is_some_and(|byte| byte & 0xC0 == 0x80) {
                    offset += 1;
                }
            }
            if left == 0 {
                break;
            }
            found = search.find(offset, options)?;
        }

        Ok(())
    }

    /// Reads the match that pcre2_match, which answered `count`, left in `data`.
    ///
    /// # Safety
    ///
    /// `data` is match data made for this pattern and used for a match against `subject`.
    unsafe fn found<'subject>(
        &self,
        data: *mut ffi::MatchData,
        count: c_int,
        subject: &'subject [u8],
        warn: &mut Warn<'_>,
    ) -> Result<Option<Matches<'subject>>, PregError> {
        if count == ffi::ERROR_NOMATCH {
            return Ok(None);
        }
        if count < 0 {
            return Err(match_error(count));
        }
        let count = if count == 0 { self.groups } else { count as usize };
        // SAFETY: the caller passes the match's data.
        let ovector = unsafe { ffi::pcre2_get_ovector_pointer_8(data) };
        // SAFETY: the ovector holds `2 * groups` offsets, and `count` is at most `groups`.
        let offsets = unsafe { std::slice::from_raw_parts(ovector, 2 * count) };
        // \K inside a lookaround can end a match before it starts.
        if let [start, end, ..] = offsets
            && end < start
        {
            warn("preg_match(): Get subpatterns list failed");
            return Err(PregError::Internal);
        }
        let groups = self.groups_of(offsets, subject);
        // SAFETY: the caller passes the match's data.
        let mark = unsafe { mark_of(data) };

        Ok(Some(Matches { groups, mark }))
    }
}

/// The name of the last `(*MARK)` the match in `data` passed.
///
/// # Safety
///
/// `data` is match data a match filled.
unsafe fn mark_of(data: *mut ffi::MatchData) -> Option<Vec<u8>> {
    // SAFETY: the caller passes a match's data.
    let mark = unsafe { ffi::pcre2_get_mark_8(data) };
    // SAFETY: a mark, when there is one, ends in NUL and lives as long as the match data.
    (!mark.is_null()).then(|| unsafe { CStr::from_ptr(mark.cast()) }.to_bytes().to_vec())
}

/// The match data of one search through `subject`.
struct Search<'search> {
    regex: &'search Regex,
    context: *mut ffi::MatchContext,
    data: *mut ffi::MatchData,
    /// Whether `data` is this search's own, and not the thread's.
    owned: bool,
    subject: &'search [u8],
    /// The options of the first match, which checks a UTF subject that nothing checked yet.
    first: u32,
}

impl Search<'_> {
    /// pcre2_match from `offset`, which fills `data` and answers its count.
    ///
    /// # Safety
    ///
    /// `data` holds every group of the pattern.
    unsafe fn run(&self, offset: usize, options: u32) -> c_int {
        // The JIT reads the aligned block around the subject's first byte, so an empty subject, whose slice may point
        // nowhere, is given a byte.
        let start = if self.subject.is_empty() { c"".as_ptr().cast() } else { self.subject.as_ptr() };

        let interpreted = self.regex.interprets.get() > 0 && self.is_short();
        // As PHP does, a match with no check left to make goes straight to the JIT's code.
        let matching = if self.regex.jit.get() && options == ffi::NO_UTF_CHECK {
            ffi::pcre2_jit_match_8
        } else {
            ffi::pcre2_match_8
        };
        // SAFETY: `start` is `subject`, read for its length, and `data` and the context live through the call.
        let count = unsafe {
            matching(self.regex.code.as_ptr(), start, self.subject.len(), offset, options, self.data, self.context)
        };
        if interpreted && count < ffi::ERROR_PARTIAL {
            // The interpreter reaches a limit that the JIT may not.
            self.regex.compile_for_speed();

            // SAFETY: the caller's contract.
            return unsafe { self.run(offset, options) };
        }

        count
    }

    /// Whether the interpreter takes this match. The JIT compiles the pattern otherwise.
    fn is_short(&self) -> bool {
        // Each match costs as much as a few dozen bytes before it reads any.
        let cost = self.subject.len() + INTERPRETS / 32;
        let left = self.regex.interprets.get();
        if self.subject.len() > INTERPRETED || self.regex.groups > INTERPRETED_GROUPS || left < cost {
            self.regex.compile_for_speed();
            return false;
        }
        self.regex.interprets.set(left - cost);

        true
    }

    /// Matches from `offset`, and answers the two ends of the match and of each group up to the last that matched.
    fn find(&mut self, offset: usize, options: u32) -> Result<Option<&[usize]>, PregError> {
        // SAFETY: `data` holds every group of this pattern.
        let count = unsafe { self.run(offset, options) };
        if count == ffi::ERROR_NOMATCH {
            return Ok(None);
        }
        if count < 0 {
            return Err(match_error(count));
        }
        let count = if count == 0 { self.regex.groups } else { count as usize };
        // SAFETY: a match filled `data`.
        let ovector = unsafe { ffi::pcre2_get_ovector_pointer_8(self.data) };
        // SAFETY: the ovector holds `2 * groups` offsets, `count` is at most `groups`, and the next match, which takes
        // `self` again, is the next to write them.
        let offsets = unsafe { std::slice::from_raw_parts(ovector, 2 * count) };
        // \K inside a lookaround can end a match before it starts.
        if let [start, end, ..] = offsets
            && end < start
        {
            return Err(PregError::Internal);
        }

        Ok(Some(offsets))
    }
}

impl Drop for Search<'_> {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: the search's own data is freed once, here, and nothing borrows it any more.
            unsafe { ffi::pcre2_match_data_free_8(self.data) }
        }
    }
}

/// Writes `replacement` to `out`, with each group it names as the match at `offsets` in `subject` holds it.
fn expand(replacement: &[u8], subject: &[u8], offsets: &[usize], out: &mut Vec<u8>) {
    let mut at = 0;
    let mut last = 0;
    while at < replacement.len() {
        let byte = replacement[at];
        if byte == b'\\' || byte == b'$' {
            // A backslash before one of the two writes it as itself.
            if last == b'\\' {
                out.pop();
                out.push(byte);
                at += 1;
                last = 0;
                continue;
            }
            if let Some((group, size)) = backreference(&replacement[at..]) {
                // A group that didn't match holds PCRE2_UNSET, which no range of the subject reaches.
                if let Some(&[start, end]) = offsets.get(2 * group..2 * group + 2) {
                    out.extend_from_slice(subject.get(start..end).unwrap_or_default());
                }
                at += size;
                continue;
            }
        }
        out.push(byte);
        last = byte;
        at += 1;
    }
}

/// preg_get_backref: the group `text` names at its start, and the bytes that name it.
fn backreference(text: &[u8]) -> Option<(usize, usize)> {
    let braced = text.starts_with(b"${");
    let mut at = if braced { 2 } else { 1 };
    let digit = |at: usize| text.get(at).filter(|byte| byte.is_ascii_digit()).map(|byte| usize::from(byte - b'0'));
    let mut group = digit(at)?;
    at += 1;
    if let Some(second) = digit(at) {
        group = group * 10 + second;
        at += 1;
    }
    if braced {
        if text.get(at) != Some(&b'}') {
            return None;
        }
        at += 1;
    }

    Some((group, at))
}

/// What `preg_last_error()` answers for pcre2_match's error `count`.
fn match_error(count: c_int) -> PregError {
    match count {
        ffi::ERROR_MATCHLIMIT => PregError::BacktrackLimit,
        ffi::ERROR_DEPTHLIMIT => PregError::RecursionLimit,
        ffi::ERROR_BADUTFOFFSET => PregError::BadUtf8Offset,
        ffi::ERROR_JIT_STACKLIMIT => PregError::JitStackLimit,
        ffi::ERROR_UTF8_ERR21..=ffi::ERROR_UTF8_ERR1 => PregError::BadUtf8,
        _ => PregError::Internal,
    }
}

fn error_message(error: c_int) -> String {
    let mut message = [0u8; 128];
    // SAFETY: the buffer's length goes with it, and PCRE2 ends the message in NUL within it.
    unsafe { ffi::pcre2_get_error_message_8(error, message.as_mut_ptr(), message.len()) };

    CStr::from_bytes_until_nul(&message).map(|message| message.to_string_lossy().into_owned()).unwrap_or_default()
}

/// A thread's match limits and JIT stack, at PHP's defaults.
/// The groups the thread's match data holds, as PHP's `PCRE_MATCH_SIZE` keeps one for a pattern of as many.
const MATCHER_GROUPS: usize = 32;

struct Matcher {
    data: *mut ffi::MatchData,
    context: *mut ffi::MatchContext,
    stack: *mut ffi::JitStack,
}

impl Matcher {
    fn new() -> Self {
        // SAFETY: a null general context takes the default allocator.
        let context = unsafe { ffi::pcre2_match_context_create_8(null_mut()) };
        limit(context);
        // PHP's `PCRE_JIT_STACK_MIN_SIZE` and `PCRE_JIT_STACK_MAX_SIZE`.
        // SAFETY: a null general context takes the default allocator.
        let stack = unsafe { ffi::pcre2_jit_stack_create_8(32 * 1024, 192 * 1024, null_mut()) };
        // SAFETY: the context only points to the stack, and both live until the thread ends.
        unsafe { ffi::pcre2_jit_stack_assign_8(context, None, stack.cast()) };

        // SAFETY: a null general context takes the default allocator.
        let data = unsafe { ffi::pcre2_match_data_create_8(MATCHER_GROUPS as u32, null_mut()) };

        Self { data, context, stack }
    }
}

/// Gives the context PHP's `pcre.backtrack_limit` and `pcre.recursion_limit` as they are set now.
fn limit(context: *mut ffi::MatchContext) {
    let set = |name: &[u8]| {
        let value = crate::ini::ini_get(name).unwrap_or_default();
        u32::try_from(crate::number::intval(&value, 10)).unwrap_or(u32::MAX)
    };
    // SAFETY: `context` is a live match context of this thread.
    unsafe { ffi::pcre2_set_match_limit_8(context, set(b"pcre.backtrack_limit")) };
    // SAFETY: as above.
    unsafe { ffi::pcre2_set_depth_limit_8(context, set(b"pcre.recursion_limit")) };
}

/// Has this thread's matches keep the limits a setting just changed.
pub(crate) fn set_limits() {
    MATCHER.with(|matcher| limit(matcher.context));
}

impl Drop for Matcher {
    fn drop(&mut self) {
        // SAFETY: the data came from PCRE2 and is freed once, here.
        unsafe { ffi::pcre2_match_data_free_8(self.data) };
        // SAFETY: the context came from PCRE2 and is freed once, here.
        unsafe { ffi::pcre2_match_context_free_8(self.context) };
        // SAFETY: as the context.
        unsafe { ffi::pcre2_jit_stack_free_8(self.stack) };
    }
}

/// The parts of pcre2.h, for 8-bit code units, that this file uses.
mod ffi {
    use std::ffi::c_int;
    use std::ffi::c_void;

    pub enum Code {}
    pub enum CompileContext {}
    pub enum MatchContext {}
    pub enum MatchData {}
    pub enum JitStack {}
    pub type JitCallback = unsafe extern "C" fn(*mut c_void) -> *mut JitStack;

    pub const ANCHORED: u32 = 0x8000_0000;
    pub const NO_UTF_CHECK: u32 = 0x4000_0000;
    pub const NOTEMPTY_ATSTART: u32 = 0x0000_0008;
    pub const CASELESS: u32 = 0x0000_0008;
    pub const DOLLAR_ENDONLY: u32 = 0x0000_0010;
    pub const DOTALL: u32 = 0x0000_0020;
    pub const DUPNAMES: u32 = 0x0000_0040;
    pub const EXTENDED: u32 = 0x0000_0080;
    pub const MULTILINE: u32 = 0x0000_0400;
    pub const NO_AUTO_CAPTURE: u32 = 0x0000_2000;
    pub const UCP: u32 = 0x0002_0000;
    pub const UNGREEDY: u32 = 0x0004_0000;
    pub const UTF: u32 = 0x0008_0000;
    pub const NEVER_BACKSLASH_C: u32 = 0x0010_0000;
    pub const EXTRA_CASELESS_RESTRICT: u32 = 0x0000_0080;
    pub const JIT_COMPLETE: u32 = 0x0000_0001;
    pub const ERROR_NOMATCH: c_int = -1;
    pub const ERROR_UTF8_ERR1: c_int = -3;
    pub const ERROR_UTF8_ERR21: c_int = -23;
    pub const ERROR_BADUTFOFFSET: c_int = -36;
    pub const ERROR_JIT_STACKLIMIT: c_int = -46;
    pub const ERROR_PARTIAL: c_int = -2;
    pub const ERROR_MATCHLIMIT: c_int = -47;
    pub const ERROR_DEPTHLIMIT: c_int = -53;
    pub const ERROR_BACKSLASH_C_CALLER_DISABLED: c_int = 183;
    pub const INFO_ALLOPTIONS: u32 = 0;
    pub const INFO_CAPTURECOUNT: u32 = 4;
    pub const INFO_NAMECOUNT: u32 = 17;
    pub const INFO_NAMEENTRYSIZE: u32 = 18;
    pub const INFO_NAMETABLE: u32 = 19;
    pub const INFO_HASBACKSLASHC: u32 = 23;

    unsafe extern "C" {
        pub fn pcre2_compile_context_create_8(general: *mut c_void) -> *mut CompileContext;
        pub fn pcre2_compile_context_free_8(context: *mut CompileContext);
        pub fn pcre2_set_compile_extra_options_8(context: *mut CompileContext, options: u32) -> c_int;
        pub fn pcre2_compile_8(
            pattern: *const u8,
            length: usize,
            options: u32,
            error: *mut c_int,
            offset: *mut usize,
            context: *mut CompileContext,
        ) -> *mut Code;
        pub fn pcre2_code_free_8(code: *mut Code);
        pub fn pcre2_jit_match_8(
            code: *const Code,
            subject: *const u8,
            length: usize,
            start: usize,
            options: u32,
            data: *mut MatchData,
            context: *mut MatchContext,
        ) -> c_int;
        pub fn pcre2_jit_compile_8(code: *mut Code, options: u32) -> c_int;
        pub fn pcre2_pattern_info_8(code: *const Code, what: u32, value: *mut c_void) -> c_int;
        pub fn pcre2_match_data_create_from_pattern_8(code: *const Code, general: *mut c_void) -> *mut MatchData;
        pub fn pcre2_match_data_create_8(ovecsize: u32, general: *mut c_void) -> *mut MatchData;
        pub fn pcre2_match_data_free_8(data: *mut MatchData);
        pub fn pcre2_get_ovector_pointer_8(data: *mut MatchData) -> *mut usize;
        pub fn pcre2_get_mark_8(data: *mut MatchData) -> *const u8;
        pub fn pcre2_match_context_create_8(general: *mut c_void) -> *mut MatchContext;
        pub fn pcre2_match_context_free_8(context: *mut MatchContext);
        pub fn pcre2_set_match_limit_8(context: *mut MatchContext, limit: u32) -> c_int;
        pub fn pcre2_set_depth_limit_8(context: *mut MatchContext, limit: u32) -> c_int;
        pub fn pcre2_jit_stack_create_8(start: usize, max: usize, general: *mut c_void) -> *mut JitStack;
        pub fn pcre2_jit_stack_assign_8(context: *mut MatchContext, callback: Option<JitCallback>, data: *mut c_void);
        pub fn pcre2_jit_stack_free_8(stack: *mut JitStack);
        pub fn pcre2_match_8(
            code: *const Code,
            subject: *const u8,
            length: usize,
            start: usize,
            options: u32,
            data: *mut MatchData,
            context: *mut MatchContext,
        ) -> c_int;
        pub fn pcre2_get_error_message_8(error: c_int, buffer: *mut u8, length: usize) -> c_int;
    }
}

/// PHP's `preg_quote`: a backslash before each byte a pattern reads as more than itself, and before `delimiter`'s
/// first byte.
#[must_use]
pub fn preg_quote(text: &[u8], delimiter: Option<&[u8]>) -> Vec<u8> {
    let delimiter = delimiter.map(|delimiter| delimiter.first().copied().unwrap_or(0));
    let mut quoted = Vec::with_capacity(text.len());
    for &byte in text {
        match byte {
            b'.' | b'\\' | b'+' | b'*' | b'?' | b'[' | b'^' | b']' | b'$' | b'(' | b')' | b'{' | b'}' | b'=' | b'!'
            | b'>' | b'<' | b'|' | b':' | b'-' | b'#' => quoted.extend_from_slice(&[b'\\', byte]),
            0 => quoted.extend_from_slice(b"\\000"),
            _ if delimiter == Some(byte) => quoted.extend_from_slice(&[b'\\', byte]),
            _ => quoted.push(byte),
        }
    }

    quoted
}
