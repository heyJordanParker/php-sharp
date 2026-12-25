//! A class value is the text that names its type, as `App\Orders\Counted`.
//!
//! A generic class's keeps its type arguments, so two of one class with other arguments are not equal.

use std::mem::ManuallyDrop;

use crate::value::List;
use crate::value::Text;

/// What one class's declaration states, as compiled code writes it.
#[repr(C)]
pub struct Facts {
    value: ManuallyDrop<Text>,
    flags: u64,
    base: Option<ManuallyDrop<Text>>,
    backing: Option<ManuallyDrop<Text>>,
    interfaces: *const ManuallyDrop<Text>,
    count: usize,
}

/// The program's records in the order of their class values, behind the two words of an object no release ends.
#[repr(C)]
pub struct Records {
    holders: i64,
    table: usize,
    count: usize,
    all: *const Facts,
}

/// The record of the class value, or for a generic type it has none of, the record of its definition.
///
/// # Safety
///
/// `records` is the table compiled code writes.
unsafe fn find<'records>(records: *const Records, value: &[u8]) -> Option<&'records Facts> {
    // SAFETY: the table holds `count` records, which live as long as the program.
    let table = unsafe { &*records };
    // SAFETY: as above.
    let all = unsafe { std::slice::from_raw_parts(table.all, table.count) };
    let of = |value: &[u8]| {
        let found = all.binary_search_by(|facts| facts.value[..].cmp(value)).ok()?;

        all.get(found)
    };

    of(value).or_else(|| of(&value[..arguments_of_a_class(value)?]))
}

/// Whether the class has the flag.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_has(records: *const Records, value: ManuallyDrop<Text>, flag: i64) -> bool {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.is_some_and(|facts| facts.flags & flag.cast_unsigned() != 0)
}

/// The class value of the class the class extends.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_base(records: *const Records, value: ManuallyDrop<Text>) -> Option<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.and_then(|facts| facts.base.as_deref().cloned())
}

/// The class value of the type an enum's cases are backed by.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_backing(records: *const Records, value: ManuallyDrop<Text>) -> Option<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };

    found.and_then(|facts| facts.backing.as_deref().cloned())
}

/// The class values of the interfaces the class implements.
///
/// # Safety
///
/// `records` is the table compiled code writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_class_interfaces(records: *const Records, value: ManuallyDrop<Text>) -> List<Text> {
    // SAFETY: the caller's.
    let found = unsafe { find(records, &value) };
    let interfaces = found.map_or(&[][..], |facts| {
        // SAFETY: a record holds `count` interfaces.
        unsafe { std::slice::from_raw_parts(facts.interfaces, facts.count) }
    });

    List::new(interfaces.iter().map(|interface| Text::clone(interface)).collect())
}

/// What `name()` gives: the text with PHP#'s dots, and a generic class without its type arguments, as PHP's engine
/// names it.
fn name(value: &[u8]) -> Vec<u8> {
    let named = match arguments_of_a_class(value) {
        Some(start) => &value[..start],
        None => value,
    };

    named.iter().map(|byte| if *byte == b'\\' { b'.' } else { *byte }).collect()
}

/// Where the type arguments start, for the text of a class with them. `List`, `Map` and the other built-in types have
/// no namespace, and they keep theirs.
fn arguments_of_a_class(value: &[u8]) -> Option<usize> {
    let start = value.iter().position(|byte| *byte == b'<')?;
    if !value[..start].contains(&b'\\') || value.starts_with(b"Sharp\\Async<") {
        return None;
    }
    let mut open = 0usize;
    for (index, byte) in value.iter().enumerate().skip(start) {
        match byte {
            b'<' => open += 1,
            b'>' => {
                open = open.saturating_sub(1);
                // A `?` or a `|` after the arguments makes the class one part of a longer type.
                if open == 0 {
                    return (index == value.len() - 1).then_some(start);
                }
            }
            _ => {}
        }
    }

    None
}

/// The name of the class value, which compiled code still owns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_class_name(value: ManuallyDrop<Text>) -> Text {
    Text::new(name(&value))
}

#[cfg(test)]
mod tests {
    use super::name;

    #[test]
    fn a_generic_class_is_named_without_its_type_arguments() {
        assert_eq!(name(br"App\Square<App\Square<int>>"), b"App.Square");
        assert_eq!(name(br"List<App\Square<int>>"), b"List<App.Square<int>>");
        assert_eq!(name(br"App\Square<int>?"), b"App.Square<int>?");
        assert_eq!(name(br"Sharp\Async<int>"), b"Sharp.Async<int>");
        assert_eq!(name(b"int|string"), b"int|string");
    }
}
