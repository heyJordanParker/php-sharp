//! An array's layout, which compiled code reads where it lies: what a `foreach` walks.

use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;

/// The word `at` bytes into the object at `object`.
fn word(object: u64, at: usize) -> u64 {
    // SAFETY: each test reads within the object, or within the memory the object points at.
    unsafe { *((object as usize + at) as *const u64) }
}

fn byte(object: u64, at: usize) -> u8 {
    u8::try_from(word(object, at) & 0xFF).unwrap_or_default()
}

const INT: u8 = 2;
const BOOL: u8 = 1;

#[test]
fn a_list_holds_its_values_in_a_row() {
    let array = Array::list([Mixed::Int(10), Mixed::Bool(true), Mixed::Int(30)]);
    let [object, _] = Mixed::Array(array).into_slot();

    assert_eq!(byte(object, 16), 0);
    assert_eq!(word(object, 32), 3);
    let start = word(object, 24);
    assert_eq!((word(start, 0), word(start, 8)), (u64::from(INT), 10));
    assert_eq!((word(start, 16), byte(start, 24)), (u64::from(BOOL), 1));
    assert_eq!((word(start, 32), word(start, 40)), (u64::from(INT), 30));
}

#[test]
fn a_table_holds_an_entry_of_32_bytes_for_each_key() {
    let mut array = Array::new();
    array.insert(Key::Word(7), Mixed::Int(70));
    array.insert(Key::Text(Text::new(b"name".to_vec())), Mixed::Int(80));
    array.insert(Key::Word(9), Mixed::Int(90));
    array.remove(&Key::Word(7));
    let [object, _] = Mixed::Array(array).into_slot();

    assert_eq!(byte(object, 16), 1);
    let table = word(object, 24);
    assert_eq!(word(table, 16), 2, "the entries the table has");
    assert_eq!(word(table, 32), 3, "the entries it holds, with those removed");
    let start = word(table, 24);
    assert_eq!(word(start, 24) >> 32, 0xFFFF_FFFE, "a removed entry");
    assert_eq!((word(start, 32), word(start, 40)), (80, u64::from(INT)));
    assert_ne!(word(start, 56) & (1 << 31), 0, "a `string` key");
    let text = word(start, 48);
    assert_eq!(word(text, 16) & 0xFFFF_FFFF, 4, "the length of the key's text");
    assert_eq!((word(start, 64), word(start, 80), word(start, 88) & 0xFFFF_FFFF), (90, 9, 0));
}
