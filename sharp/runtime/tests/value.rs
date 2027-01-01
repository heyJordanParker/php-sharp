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
use std::mem::ManuallyDrop;

#[test]
fn a_view_shares_the_buffer_and_keeps_it() {
    let text = Text::new(b"one two".to_vec());
    let two = text.view(4..7);
    assert_eq!(two.as_ptr(), text[4..].as_ptr());
    assert_eq!(text.holders(), 2);
    let w = two.view(1..2);
    assert_eq!(text.holders(), 3);
    drop(text);
    assert_eq!((&*two, &*w), (&b"two"[..], &b"w"[..]));
}

#[test]
fn texts_join_into_one_of_their_own() {
    let parts = [Text::new(b"a".to_vec()), sharp_text_int(i64::MIN)];
    // SAFETY: the array holds its two texts.
    let joined = unsafe { sharp_text_join(parts.as_ptr(), parts.len()) };
    assert_eq!(&*joined, b"a-9223372036854775808");
    assert_eq!((parts[0].holders(), joined.holders()), (1, 1));
    let same = Text::new(joined.to_vec());
    let [joined, same] = [joined, same].map(|text| ManuallyDrop::new(Some(text)));
    assert!(sharp_text_equals(joined.clone(), same.clone()));
    drop([joined, same].map(ManuallyDrop::into_inner));
}

/// The join of the texts, as compiled code asks for it.
fn joined(parts: &[Text]) -> Text {
    // SAFETY: the slice holds its texts.
    unsafe { sharp_text_join(parts.as_ptr(), parts.len()) }
}

#[test]
fn a_text_that_grows_part_by_part_keeps_each_text_it_was() {
    let mut expected = vec![b'x'; 300];
    let mut text = Text::new(expected.clone());
    let mut earlier = Vec::new();
    for part in 0..500 {
        earlier.push((text.clone(), expected.len()));
        let part = sharp_text_int(part);
        expected.extend_from_slice(&part);
        text = joined(&[text, part]);
    }
    assert_eq!(&*text, &*expected);
    for (text, length) in earlier {
        assert_eq!(&*text, &expected[..length]);
    }
}

#[test]
fn a_growing_text_is_copied_only_when_its_buffer_is_full() {
    let mut text = Text::new(vec![b'x'; 300]);
    let mut buffers = std::collections::BTreeSet::new();
    for _ in 0..10_000 {
        text = joined(&[text, Text::new(b"12345678".to_vec())]);
        buffers.insert(text.as_ptr());
    }
    assert_eq!(text.len(), 80_300);
    assert!(buffers.len() < 20, "the text was copied {} times", buffers.len());
}

#[test]
fn two_texts_that_grow_from_one_hold_their_own_ends() {
    let start = joined(&[Text::new(vec![b'x'; 300]), Text::new(b"-".to_vec())]);
    let one = joined(&[start.clone(), Text::new(b"one".to_vec())]);
    let two = joined(&[start.clone(), Text::new(b"two".to_vec())]);
    let both = joined(&[one.clone(), one.clone()]);
    drop(start);
    assert!(one.ends_with(b"x-one") && two.ends_with(b"x-two"));
    assert_eq!((one.len(), two.len(), both.len()), (304, 304, 608));
    assert_eq!(&both[304..], &*one);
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
