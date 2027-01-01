use std::mem::ManuallyDrop;

use sharp_runtime::array::array_chunk;
use sharp_runtime::array::array_column;
use sharp_runtime::array::array_diff_assoc;
use sharp_runtime::array::array_is_list;
use sharp_runtime::array::array_keys;
use sharp_runtime::array::array_map;
use sharp_runtime::array::array_pad;
use sharp_runtime::array::array_reverse;
use sharp_runtime::array::array_shift;
use sharp_runtime::array::array_slice;
use sharp_runtime::array::array_splice;
use sharp_runtime::array::array_sum;
use sharp_runtime::array::array_unshift;
use sharp_runtime::array::array_values;
use sharp_runtime::compiled::sharp_array_next;
use sharp_runtime::cycles::gc_collect_cycles;
use sharp_runtime::cycles::sharp_cycles;
use sharp_runtime::json::json_encode;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names::Words;
use sharp_runtime::shared::Shared;
use sharp_runtime::shared::sharp_shared_get;
use sharp_runtime::shared::sharp_shared_new;
use sharp_runtime::shared::sharp_shared_set;
use sharp_runtime::sort::sort;
use sharp_runtime::value::Key;
use sharp_runtime::var::serialize;

#[test]
fn every_holder_of_a_shared_value_reads_what_any_of_them_wrote() {
    let first = Words::new(Mixed::text(b"first"));
    // SAFETY: the words are a value's.
    let one = unsafe { sharp_shared_new(&raw const first) };
    let two = one.clone();

    let second = Words::new(Mixed::text(b"second"));
    // SAFETY: as above.
    unsafe { sharp_shared_set(ManuallyDrop::new(two.clone()), &raw const second) };

    // SAFETY: the function gives one holder.
    let read = unsafe { sharp_shared_get(ManuallyDrop::new(one)).take() };
    assert!(matches!(read, Mixed::String(text) if &*text == b"second"));
    assert!(matches!(two.get(), Mixed::String(text) if &*text == b"second"));
}

#[test]
fn a_shared_value_s_word_and_tag_follow_the_header() {
    let shared = Shared::new(Mixed::Int(7));
    // SAFETY: a `Shared` is the one pointer to its object.
    let object = unsafe { std::mem::transmute_copy::<Shared, *const u64>(&shared) };
    let words = [2, 3].map(|place| {
        // SAFETY: the header's two words and then the value's two are the object's.
        let word = unsafe { object.add(place) };
        // SAFETY: as above.
        unsafe { word.read() }
    });

    assert_eq!(words, [7, 2]);
}

fn written(array: &Array) -> String {
    let json = json_encode(&Mixed::Array(array.clone()), 0, 512);

    json.map(|json| String::from_utf8_lossy(&json).into_owned()).unwrap_or_default()
}

/// `$held = [3, 1, 2]; $one = &$held[1]; $one = 9;`
fn referenced() -> (Array, Shared) {
    let mut array = Array::list([3, 1, 2].map(Mixed::Int));
    let shared = array.share(&Key::Word(1));
    shared.set(Mixed::Int(9));

    (array, shared)
}

/// PHP 8.5 gives these.
#[test]
fn every_reader_of_an_array_reads_through_the_reference_an_entry_holds() {
    let (array, _shared) = referenced();
    let mut warn = |_: &str| {};

    assert_eq!(written(&array), "[3,9,2]");
    assert!(array_is_list(&array));
    assert_eq!(written(&array_keys(&array, None, false)), "[0,1,2]");
    assert_eq!(written(&array_keys(&array, Some(&Mixed::Int(9)), true)), "[1]");
    assert_eq!(written(&array_values(&array)), "[3,9,2]");
    assert_eq!(written(&array_reverse(&array, false)), "[2,9,3]");
    assert_eq!(written(&array_slice(&array, 1, None, false)), "[9,2]");
    assert_eq!(written(&array_pad(&array, 5, &Mixed::Int(0)).unwrap_or_default()), "[3,9,2,0,0]");
    assert!(matches!(array_sum(&array, &mut warn), Mixed::Int(14)));
    assert_eq!(written(&array_chunk(&array, 2, false).unwrap_or_default()), "[[3,9],[2]]");
    assert_eq!(written(&array_map(&mut |given| given[0].clone(), &array)), "[3,9,2]");
    assert_eq!(written(&array_diff_assoc(&array, &[Array::list([Mixed::Int(3)])], &mut warn)), "{\"1\":9,\"2\":2}");
    let rows = Array::list([Mixed::Array(array.clone())]);
    assert_eq!(written(&array_column(&rows, Some(&Key::Word(1)), None, &mut warn)), "[9]");
    assert_eq!(serialize(&Mixed::Array(array.clone())), b"a:3:{i:0;i:3;i:1;i:9;i:2;i:2;}");

    let mut taken = array.clone();
    assert!(matches!(array_shift(&mut taken), Some(Mixed::Int(3))));
    assert_eq!(written(&taken), "[9,2]");
    array_unshift(&mut taken, &[Mixed::Int(0)]);
    assert_eq!(written(&taken), "[0,9,2]");
    assert_eq!(written(&array_splice(&mut taken, 0, Some(1), &Array::new())), "[0]");
    assert_eq!(written(&taken), "[9,2]");
    let mut sorted = array.clone();
    sort(&mut sorted, 0, &mut warn);
    assert_eq!(written(&sorted), "[2,3,9]");

    let mut position = 1;
    let (mut key, mut value) = ([0; 2], [0; 2]);
    assert!(sharp_array_next(ManuallyDrop::new(array.clone()), &mut position, &mut key, &mut value));
    assert_eq!(value, [9, 2]);
}

#[test]
fn a_write_to_a_referenced_entry_writes_the_shared_value_which_a_copy_holds_too() {
    let (mut array, shared) = referenced();
    let mut copy = array.clone();

    copy.insert(Key::Word(1), Mixed::Int(7));

    assert_eq!((written(&array), written(&copy)), ("[3,7,2]".to_owned(), "[3,7,2]".to_owned()));
    assert!(matches!(shared.get(), Mixed::Int(7)));

    shared.set(Mixed::Null);
    assert!(!array.is_set(&Key::Word(1)));

    array.bind(Key::Word(3), shared);
    array.insert(Key::Word(3), Mixed::Int(4));
    assert_eq!(written(&array), "[3,4,2,4]");
}

/// `$a = [1]; $a[0] = &$a; unset($a); echo gc_collect_cycles();` prints 1.
#[test]
fn the_collector_frees_an_array_that_holds_itself_through_a_reference() {
    sharp_cycles();
    let mut array = Array::list([Mixed::Int(1)]);
    let shared = array.share(&Key::Word(0));
    shared.set(Mixed::Array(array.clone()));
    drop((array, shared));

    assert_eq!(gc_collect_cycles(), 1);
}
