use sharp_runtime::builtin::sharp_int_padded;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Closure;
use sharp_runtime::value::Held;
use sharp_runtime::value::List;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_list_extend_mixed;
use sharp_runtime::value::sharp_text_append;
use sharp_runtime::value::sharp_text_equals;
use sharp_runtime::value::sharp_text_int;
use sharp_runtime::value::sharp_text_join;
use sharp_runtime::value::sharp_text_join_onto;
use sharp_runtime::value::sharp_text_lines;
use std::mem::ManuallyDrop;

/// The bytes as compiled code names them for a text it joins: where they start, and how many there are from bit 29 on.
fn part_of(bytes: &[u8]) -> [u64; 2] {
    [bytes.as_ptr() as u64, (bytes.len() as u64) << 29]
}

#[test]
fn a_view_shares_the_buffer_and_keeps_it() {
    let text = Text::new(b"one two three four five six".to_vec());
    let two = text.view(4..27);
    assert_eq!(two.as_ptr(), text[4..].as_ptr());
    assert_eq!(text.holders(), 2);
    let three = two.view(4..23);
    assert_eq!(text.holders(), 3);
    drop(text);
    assert_eq!((&*two, &*three), (&b"two three four five six"[..], &b"three four five six"[..]));
}

#[test]
fn texts_join_into_one_of_their_own() {
    let text = Text::new(b"ab".to_vec());
    let part = part_of(&text);
    let int = |value: i64| [value.cast_unsigned(), u64::MAX];
    let parts = [part, int(i64::MIN), int(0), part, int(1234567)];
    // SAFETY: the array holds its parts.
    let joined = unsafe { sharp_text_join(parts.as_ptr(), parts.len()) };
    assert_eq!(&*joined, b"ab-92233720368547758080ab1234567");
    assert_eq!((text.holders(), joined.holders()), (1, 1));
    assert_eq!(&*sharp_text_int(-70), b"-70");
    let same = Text::new(joined.to_vec());
    let [joined, same] = [joined, same].map(|text| ManuallyDrop::new(Some(text)));
    assert!(sharp_text_equals(joined.clone(), same.clone()));
    drop([joined, same].map(ManuallyDrop::into_inner));
}

#[test]
fn a_part_with_zeros_before_it_is_the_text_the_runtime_makes_of_it() {
    for value in [0, 7, 42, 99, 100, 12345, i64::MAX, -1, -42, i64::MIN] {
        for width in 1..=18 {
            let parts = [[value.cast_unsigned(), u64::MAX - width], [value.cast_unsigned(), u64::MAX]];
            // SAFETY: the array holds its parts.
            let joined = unsafe { sharp_text_join(parts.as_ptr(), parts.len()) };
            let mut expected = sharp_int_padded(value, width.cast_signed()).to_vec();
            expected.extend_from_slice(value.to_string().as_bytes());
            assert_eq!(&*joined, &*expected, "{value} {width}");
        }
    }
}

#[test]
fn a_text_grows_in_place_until_somebody_else_holds_it() {
    let mut text = Text::new(Vec::new());
    let mut expected = Vec::new();
    for number in 0..1000 {
        let parts = [[number, u64::MAX]];
        let held = (number % 100 == 0).then(|| (text.clone(), expected.clone()));
        // SAFETY: the array holds its part.
        text = unsafe { sharp_text_append(text, parts.as_ptr(), parts.len()) };
        expected.extend_from_slice(number.to_string().as_bytes());
        assert_eq!(&*text, &*expected);
        assert!(held.is_none_or(|(held, before)| *held == *before));
    }
    let own = [part_of(&text)];
    // SAFETY: as above, and the text holds the bytes.
    let twice = unsafe { sharp_text_append(text, own.as_ptr(), own.len()) };
    assert_eq!(&*twice, [&*expected, &*expected].concat());
}

#[test]
fn parts_after_a_text_leave_its_other_holders_what_they_hold() {
    for length in [3, 5000] {
        let start = vec![b'a'; length];
        let mut text = Text::of(b"");
        // SAFETY: the parts are the bytes of the slices, which outlive the call.
        let grown = [part_of(&start), part_of(b"b")];
        text = unsafe { sharp_text_append(text, grown.as_ptr(), 2) };
        let kept = text.clone();
        let more = [part_of(b"c"), part_of(b"d")];
        // SAFETY: as above.
        let joined = unsafe { sharp_text_join_onto(text, more.as_ptr(), 2) };
        assert_eq!(kept.len(), length + 1);
        assert_eq!(joined.len(), length + 3);
        assert!(joined.starts_with(&kept) && joined.ends_with(b"bcd"));
        drop(kept);
        // SAFETY: as above.
        let last = unsafe { sharp_text_join_onto(joined, more.as_ptr(), 1) };
        assert!(last.len() == length + 4 && last.ends_with(b"bcdc"));
    }
}

#[test]
fn a_text_is_cut_at_each_place_of_a_byte() {
    for length in 0..130 {
        for step in [1, 2, 3, 7, 8, 9, 63, 64, 200] {
            let bytes: Vec<u8> =
                (0..length).map(|at| if at % step == step - 1 { b',' } else { [0xAC, b'-', b'a'][at % 3] }).collect();
            let parts = Text::new(bytes.clone()).cut(b',');
            let expected: Vec<&[u8]> = bytes.split(|&byte| byte == b',').collect();
            assert_eq!(parts.iter().map(|part| &**part).collect::<Vec<_>>(), expected, "{length} {step}");
        }
    }
}

#[test]
fn a_text_has_a_line_after_each_line_end() {
    let lines = |text: &[u8]| {
        let text = ManuallyDrop::new(Text::of(text));
        let lines = sharp_text_lines(text.clone());
        drop(ManuallyDrop::into_inner(text));

        lines.iter().map(|line| String::from_utf8_lossy(line).into_owned()).collect::<Vec<_>>()
    };
    assert_eq!(lines(b""), [""]);
    assert_eq!(lines(b"one"), ["one"]);
    assert_eq!(lines(b"one\ntwo\r\nthree\rfour\n"), ["one", "two", "three", "four", ""]);
    assert_eq!(lines(b"\n\r\r\n\n"), ["", "", "", "", ""]);
}

#[test]
fn a_list_holds_its_texts_until_its_last_holder_goes() {
    let text = Text::new(b"ab".to_vec());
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
    let text = Text::new(b"ab".to_vec());
    let mut list = List::<Held>::new(Vec::new());
    let mut more = List::<Held>::new(Vec::new());
    for value in [Mixed::String(text.clone()), Mixed::Int(2)] {
        more.add(Held::from(value));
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
    let mut list = List::new(vec![Text::new(b"ab".to_vec())]);
    let held = list.clone();

    list.add(Text::new(b"b".to_vec()));
    list.add(Text::new(b"c".to_vec()));

    let grown = list.clone();
    list.set(0, Text::new(b"d".to_vec()));

    assert_eq!((&*list[0], &*grown[0]), (b"d".as_slice(), b"ab".as_slice()));
    assert_eq!((list.len(), held.len()), (3, 1));
    assert_eq!((list.holders(), held.holders(), held[0].holders()), (1, 1, 2));
}
