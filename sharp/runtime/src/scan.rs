//! ext/standard/scanf.c, which `sscanf` and `fscanf` answer from.

use std::ffi::c_char;

/// What one conversion reads.
#[derive(Debug, PartialEq)]
pub enum Scanned {
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
}

/// Why PHP refuses a format.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// A `ValueError`.
    Value(String),
    /// A warning, after which the call answers as at the end of its text.
    Warning(&'static str),
}

/// The most variables a format may number with `%n$` when the call gives none.
const MOST_NUMBERED: u64 = 0xff;
/// The most bytes of one number.
const MOST_DIGITS: usize = 63;

/// Checks a format against the number of variables a call gives, and answers how many fields it fills.
///
/// # Errors
///
/// Returns what PHP says of a format it refuses.
pub fn fields(format: &[u8], variables: usize) -> Result<usize, Refused> {
    let format = terminated(format);
    let refused = |why: &str| Err(Refused::Value(why.to_owned()));
    let byte = |at: usize| format.get(at).copied().unwrap_or(0);
    let mut assigned: Vec<u32> = vec![0; variables];
    let (mut numbered, mut sequential, mut highest, mut next, mut at) = (false, false, 0, 0, 0);
    while at < format.len() {
        at += 1;
        if byte(at - 1) != b'%' {
            continue;
        }
        if byte(at) == b'%' {
            at += 1;
            continue;
        }
        let suppressed = byte(at) == b'*';
        if suppressed {
            at += 1;
        } else {
            let (value, end) = digits(format, at);
            if end > at && byte(end) == b'$' {
                at = end + 1;
                numbered = true;
                if sequential {
                    return refused("cannot mix \"%\" and \"%n$\" conversion specifiers");
                }
                let most = if variables == 0 { MOST_NUMBERED } else { variables as u64 };
                if value < 1 || value > most {
                    return refused("\"%n$\" argument index out of range");
                }
                next = value as usize - 1;
                if variables == 0 {
                    highest = highest.max(value as usize);
                }
            } else {
                sequential = true;
                if numbered {
                    return refused("cannot mix \"%\" and \"%n$\" conversion specifiers");
                }
            }
        }
        let (_, end) = digits(format, at);
        let sized = end > at;
        at = end;
        if matches!(byte(at), b'l' | b'L' | b'h') {
            at += 1;
        }
        if !suppressed && variables > 0 && next >= variables {
            return refused(if numbered {
                "\"%n$\" argument index out of range"
            } else {
                "Different numbers of variable names and field specifiers"
            });
        }
        let conversion = byte(at);
        at += 1;
        match conversion {
            b'n' | b'd' | b'D' | b'i' | b'o' | b'x' | b'X' | b'u' | b'f' | b'e' | b'E' | b'g' | b's' => {}
            b'c' if sized => return Err(Refused::Warning("Field width may not be specified in %c conversion")),
            b'c' => {}
            b'[' => {
                if byte(at) == b'^' {
                    at += 1;
                }
                if byte(at) == b']' {
                    at += 1;
                }
                let Some(closed) = format.get(at..).and_then(|rest| rest.iter().position(|&byte| byte == b']')) else {
                    return refused("Unmatched [ in format string");
                };
                at += closed + 1;
            }
            other => {
                let shown = String::from_utf8_lossy(&[other]).into_owned();

                return Err(Refused::Value(format!("Bad scan conversion character \"{shown}\"")));
            }
        }
        if !suppressed {
            if next >= assigned.len() {
                assigned.resize(next + 1, 0);
            }
            if let Some(count) = assigned.get_mut(next) {
                *count += 1;
            }
            next += 1;
        }
    }
    let total = match variables {
        0 if highest > 0 => highest,
        0 => next,
        given => given,
    };
    assigned.resize(total.max(assigned.len()), 0);
    for &count in assigned.iter().take(total) {
        if count > 1 {
            return refused("Variable is assigned by multiple \"%n$\" conversion specifiers");
        }
        if highest == 0 && count == 0 {
            return refused("Variable is not assigned by any conversion specifiers");
        }
    }

    Ok(total)
}

/// Reads `text` under a format [`fields`] took, gives `assign` each field it fills by its place, and answers how many
/// conversions it made, or `None` where the text ends before the first.
pub fn scan(text: &[u8], format: &[u8], mut assign: impl FnMut(usize, Scanned)) -> Option<usize> {
    let (text, format) = (terminated(text), terminated(format));
    let byte = |at: usize| format.get(at).copied().unwrap_or(0);
    let (mut read, mut at, mut next, mut made) = (0, 0, 0, 0);
    let mut ended = false;
    while at < format.len() {
        let mut wanted = byte(at);
        at += 1;
        if space(wanted) {
            while text.get(read).copied().is_some_and(space) {
                read += 1;
            }
            continue;
        }
        let mut suppressed = false;
        let mut literal = wanted != b'%';
        if !literal {
            wanted = byte(at);
            if wanted == b'%' {
                at += 1;
                literal = true;
            }
        }
        if literal {
            let Some(&found) = text.get(read) else {
                ended = true;
                break;
            };
            read += 1;
            if found != wanted {
                break;
            }
            continue;
        }
        if wanted == b'*' {
            suppressed = true;
            at += 1;
        } else {
            let (value, end) = digits(format, at);
            if end > at && byte(end) == b'$' {
                at = end + 1;
                next = value.saturating_sub(1) as usize;
            }
        }
        let (width, end) = digits(format, at);
        at = end;
        if matches!(byte(at), b'l' | b'L' | b'h') {
            at += 1;
        }
        let conversion = byte(at);
        at += 1;
        let width = usize::try_from(width).unwrap_or(usize::MAX);
        let mut put = |next: &mut usize, value: Scanned| {
            if !suppressed {
                assign(*next, value);
                *next += 1;
            }
        };
        if conversion == b'n' {
            put(&mut next, Scanned::Int(read as i64));
            made += 1;
            continue;
        }
        if text.get(read).is_none() {
            ended = true;
            break;
        }
        if !matches!(conversion, b'c' | b'[') {
            while text.get(read).copied().is_some_and(space) {
                read += 1;
            }
            if text.get(read).is_none() {
                ended = true;
                break;
            }
        }
        let rest = text.get(read..).unwrap_or_default();
        match conversion {
            b's' | b'c' => {
                let most = match width {
                    0 if conversion == b'c' => 1,
                    0 => usize::MAX,
                    width => width,
                };
                let length = rest.iter().take(most).take_while(|&&byte| !space(byte)).count();
                put(&mut next, Scanned::Text(rest[..length].to_vec()));
                read += length;
            }
            b'[' => {
                let (set, end) = Set::read(format, at);
                at = end;
                let most = if width == 0 { usize::MAX } else { width };
                let length = rest.iter().take(most).take_while(|&&byte| set.holds(byte)).count();
                if length == 0 {
                    break;
                }
                put(&mut next, Scanned::Text(rest[..length].to_vec()));
                read += length;
            }
            b'f' | b'e' | b'E' | b'g' => {
                let length = match float(rest, limit(width)) {
                    Ok(length) => length,
                    Err(searched) => {
                        ended = searched == rest.len();
                        break;
                    }
                };
                let number = std::str::from_utf8(&rest[..length]).ok().and_then(|text| text.parse().ok());
                put(&mut next, Scanned::Float(number.unwrap_or_default()));
                read += length;
            }
            _ => {
                let base = match conversion {
                    b'i' => 0,
                    b'o' => 8,
                    b'x' | b'X' => 16,
                    _ => 10,
                };
                let (length, base, digit) = integer(rest, limit(width), base);
                if !digit {
                    ended = length == rest.len();
                    break;
                }
                let length = if matches!(rest.get(length - 1), Some(b'x' | b'X')) { length - 1 } else { length };
                put(&mut next, number(&rest[..length], base, conversion == b'u'));
                read += length;
            }
        }
        made += 1;
    }

    (!(ended && made == 0)).then_some(made)
}

/// The bytes up to the first NUL, which PHP's scan stops at.
fn terminated(bytes: &[u8]) -> &[u8] {
    bytes.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// C's `isspace`.
fn space(byte: u8) -> bool {
    byte.is_ascii_whitespace() || byte == 0x0b
}

/// The number written at `at`, and where it ends.
fn digits(text: &[u8], at: usize) -> (u64, usize) {
    let mut value: u64 = 0;
    let mut end = at;
    while let Some(digit) = text.get(end).filter(|byte| byte.is_ascii_digit()) {
        value = value.saturating_mul(10).saturating_add(u64::from(digit - b'0'));
        end += 1;
    }

    (value, end)
}

/// The most bytes a number of the width takes.
fn limit(width: usize) -> usize {
    if width == 0 { MOST_DIGITS } else { width.min(MOST_DIGITS) }
}

/// How many bytes an integer takes, the base they are read in, and whether a digit is among them.
fn integer(text: &[u8], most: usize, mut base: u32) -> (usize, u32, bool) {
    let (mut sign, mut digit, mut zero, mut prefix) = (true, false, false, false);
    let mut length = 0;
    for &byte in text.iter().take(most) {
        match byte {
            b'0' => {
                if base == 16 {
                    prefix = true;
                }
                if base == 0 {
                    base = 8;
                    prefix = true;
                }
                if zero {
                    prefix = false;
                }
                zero = true;
                (sign, digit) = (false, true);
            }
            b'1'..=b'7' => {
                if base == 0 {
                    base = 10;
                }
                (sign, prefix, digit) = (false, false, true);
            }
            b'8' | b'9' => {
                if base == 0 {
                    base = 10;
                }
                if base <= 8 {
                    break;
                }
                (sign, prefix, digit) = (false, false, true);
            }
            b'a'..=b'f' | b'A'..=b'F' if base > 10 => (sign, prefix, digit) = (false, false, true),
            b'+' | b'-' if sign => sign = false,
            b'x' | b'X' if prefix && length == 1 => {
                base = 16;
                prefix = false;
            }
            _ => break,
        }
        length += 1;
    }

    (length, base, digit)
}

/// C's `strtol`, or `strtoul` for `%u`, whose value past the largest `int` is its text.
fn number(text: &[u8], base: u32, unsigned: bool) -> Scanned {
    let (negative, mut rest) = match text {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        rest => (false, rest),
    };
    if base == 16
        && let [b'0', b'x' | b'X', after @ ..] = rest
    {
        rest = after;
    }
    let mut size = Some(0u64);
    for &byte in rest {
        let Some(digit) = char::from(byte).to_digit(base.max(2)) else { break };
        size = size.and_then(|size| size.checked_mul(u64::from(base))?.checked_add(u64::from(digit)));
    }
    if unsigned {
        let value = size.map_or(u64::MAX, |size| if negative { size.wrapping_neg() } else { size });

        return i64::try_from(value).map_or_else(|_| Scanned::Text(value.to_string().into_bytes()), Scanned::Int);
    }
    let edge = if negative { i64::MIN } else { i64::MAX };
    let value = size.and_then(|size| if negative { 0i64.checked_sub_unsigned(size) } else { size.try_into().ok() });

    Scanned::Int(value.unwrap_or(edge))
}

/// How many bytes a float takes, or how many were searched where no digit starts one.
fn float(text: &[u8], most: usize) -> Result<usize, usize> {
    let (mut sign, mut digit, mut point, mut exponent) = (true, false, true, true);
    let mut length = 0;
    for &byte in text.iter().take(most) {
        match byte {
            b'0'..=b'9' => (sign, digit) = (false, true),
            b'+' | b'-' if sign => sign = false,
            b'.' if point => (sign, point) = (false, false),
            b'e' | b'E' if digit && exponent => (sign, digit, point, exponent) = (true, false, false, false),
            _ => break,
        }
        length += 1;
    }
    if digit {
        return Ok(length);
    }
    if exponent {
        return Err(length);
    }
    // An `e` with no digit after it, and maybe a sign, is left in the text.
    Ok(if matches!(text.get(length - 1), Some(b'e' | b'E')) { length - 1 } else { length - 2 })
}

/// The bytes a `%[` conversion takes.
struct Set {
    exclude: bool,
    bytes: Vec<u8>,
    ranges: Vec<(i16, i16)>,
}

impl Set {
    /// Reads the set that starts after its `[`, and answers where the format goes on.
    fn read(format: &[u8], mut at: usize) -> (Self, usize) {
        let byte = |at: usize| format.get(at).copied().unwrap_or(b']');
        let exclude = byte(at) == b'^';
        if exclude {
            at += 1;
        }
        let mut set = Self { exclude, bytes: Vec::new(), ranges: Vec::new() };
        let mut start = byte(at);
        if matches!(start, b']' | b'-') {
            set.bytes.push(start);
            at += 1;
        }
        while at < format.len() && byte(at) != b']' {
            let held = byte(at);
            if byte(at + 1) == b'-' {
                start = held;
            } else if held == b'-' {
                if byte(at + 1) == b']' {
                    set.bytes.extend([start, held]);
                } else {
                    at += 1;
                    let (one, other) = (signed(start), signed(byte(at)));
                    set.ranges.push((one.min(other), one.max(other)));
                }
            } else {
                set.bytes.push(held);
            }
            at += 1;
        }

        (set, at + 1)
    }

    fn holds(&self, byte: u8) -> bool {
        let held = signed(byte);
        let found = self.bytes.contains(&byte) || self.ranges.iter().any(|&(start, end)| start <= held && held <= end);

        found != self.exclude
    }
}

/// A byte's place as the machine's C `char`, which orders a range's ends.
fn signed(byte: u8) -> i16 {
    if c_char::MIN == 0 { i16::from(byte) } else { i16::from(byte.cast_signed()) }
}
