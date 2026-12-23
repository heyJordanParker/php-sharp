use sharp_runtime::value::Closure;
use sharp_runtime::value::List;
use sharp_runtime::value::Reference;
use sharp_runtime::value::Text;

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
