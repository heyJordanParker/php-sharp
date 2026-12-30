use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Closure;
use sharp_runtime::value::Held;
use sharp_runtime::value::List;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_list_add_mixed;
use sharp_runtime::value::sharp_list_extend_mixed;
use sharp_runtime::value::sharp_text_equals;
use sharp_runtime::value::sharp_text_int;
use sharp_runtime::value::sharp_text_join;
use std::collections::VecDeque;
use std::mem::ManuallyDrop;

#[test]
fn a_view_shares_the_buffer_and_keeps_it() {
    let bytes: Vec<u8> = (0..200).collect();
    let text = Text::new(bytes.clone());
    let late = text.view(4..200);
    assert_eq!(late.as_ptr(), text[4..].as_ptr());
    assert_eq!(text.holders(), 2);
    let later = late.view(1..180);
    assert_eq!(text.holders(), 3);
    drop(text);
    assert_eq!((&*late, &*later), (&bytes[4..], &bytes[5..184]));
}

#[test]
fn texts_join_into_one_of_their_own() {
    let parts = [Text::new(b"a".to_vec()), sharp_text_int(i64::MIN)];
    // SAFETY: a text is one word, and the array still holds both.
    let [one, two]: [u64; 2] = unsafe { std::mem::transmute_copy(&parts) };
    // SAFETY: the array holds two texts, and an int its bit names.
    let joined = unsafe { sharp_text_join([one, two, (-7i64).cast_unsigned()].as_ptr(), 3, 0b100) };
    assert_eq!(&*joined, b"a-9223372036854775808-7");
    assert_eq!((parts[0].holders(), joined.holders()), (1, 1));
    let same = Text::new(joined.to_vec());
    let [joined, same] = [joined, same].map(|text| ManuallyDrop::new(Some(text)));
    assert!(sharp_text_equals(joined.clone(), same.clone()));
    drop([joined, same].map(ManuallyDrop::into_inner));
}

#[test]
fn a_list_holds_its_texts_until_its_last_holder_goes() {
    let text = Text::new(b"a".to_vec());
    let list = List::new(vec![text.clone(), text.clone()]);
    let held = list.clone();
    assert_eq!((list.holders(), text.holders()), (2, 3));
    drop(list);
    assert_eq!((held.holders(), held.len()), (1, 2));
    drop(held);
    assert_eq!(text.holders(), 1);
}

#[test]
fn a_list_of_any_values_takes_the_values_of_another_and_holds_them_too() {
    let text = Text::new(b"a".to_vec());
    let mut list = List::<Held>::new(Vec::new());
    let mut more = List::<Held>::new(Vec::new());
    for value in [Mixed::String(text.clone()), Mixed::Int(2)] {
        let slot = value.into_slot();
        // SAFETY: the list becomes the holder of the value the slot holds.
        unsafe { sharp_list_add_mixed(&mut more, &raw const slot) };
    }

    let more = ManuallyDrop::new(more);
    // SAFETY: the function only borrows the list, and the test drops it below.
    sharp_list_extend_mixed(&mut list, unsafe { std::ptr::read(&raw const more) });
    let more = ManuallyDrop::into_inner(more);

    assert_eq!((list.len(), more.len(), text.holders()), (2, 2, 3));
    drop(more);
    assert_eq!((list.len(), text.holders()), (2, 2));
    drop(list);
    assert_eq!(text.holders(), 1);
}

unsafe extern "C" fn longer_than(closure: Reference, text: Text) -> bool {
    // SAFETY: only the test below runs this, on a closure it made with a `usize`.
    let length: &usize = unsafe { Closure::<Text, bool>::captured(&closure) };

    text.len() > *length
}

#[test]
fn a_closure_runs_its_function_with_what_it_captured() {
    let text = Text::new(b"four".to_vec());
    let closure = Closure::new(longer_than, 3usize);
    assert!(closure.call(text.clone()));
    assert!(!Closure::new(longer_than, 4usize).call(text.clone()));
    assert_eq!(text.holders(), 1);
}

#[test]
fn a_list_that_others_hold_is_copied_before_it_grows() {
    let mut list = List::new(vec![Text::new(b"a".to_vec())]);
    let held = list.clone();

    list.add(Text::new(b"b".to_vec()));
    list.add(Text::new(b"c".to_vec()));

    let grown = list.clone();
    list.set(0, Text::new(b"d".to_vec()));

    assert_eq!((&*list[0], &*grown[0]), (b"d".as_slice(), b"a".as_slice()));
    assert_eq!((list.len(), held.len()), (3, 1));
    assert_eq!((list.holders(), held.holders(), held[0].holders()), (1, 1, 2));
}

/// A list whose first elements go keeps the others as they were, whatever it is given in between.
#[test]
fn a_list_gives_its_first_elements() {
    let written = |value: usize| value.to_string().into_bytes();
    for (added, taken) in [(1, 1), (3, 2), (2, 3), (7, 5), (100, 99)] {
        let mut list = List::new(Vec::new());
        let mut expected = VecDeque::new();
        for turn in 0..400 {
            for next in turn * added..(turn + 1) * added {
                list.add(Text::copied(&written(next)));
                expected.push_back(written(next));
            }
            let copy = list.clone();
            for _ in 0..taken.min(expected.len()) {
                assert_eq!(Some(list.remove(0).to_vec()), expected.pop_front());
            }
            if turn % 50 == 0 && expected.len() > 2 {
                list.insert(1, Text::copied(&written(turn)));
                expected.insert(1, written(turn));
                assert_eq!(Some(list.remove(2).to_vec()), expected.remove(2));
            }
            assert_eq!(list.iter().map(|held| held.to_vec()).collect::<VecDeque<_>>(), expected);
            drop(copy);
        }
    }
}
