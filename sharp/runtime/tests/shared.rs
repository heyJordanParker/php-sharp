use std::mem::ManuallyDrop;

use sharp_runtime::mixed::Mixed;
use sharp_runtime::names::Words;
use sharp_runtime::shared::Shared;
use sharp_runtime::shared::sharp_shared_get;
use sharp_runtime::shared::sharp_shared_new;
use sharp_runtime::shared::sharp_shared_set;

#[test]
fn every_holder_of_a_shared_value_reads_what_any_of_them_wrote() {
    // SAFETY: `Words::new` gives one holder.
    let one = unsafe { sharp_shared_new(Words::new(Mixed::text(b"first"))) };
    let two = one.clone();

    // SAFETY: as above.
    unsafe { sharp_shared_set(ManuallyDrop::new(two.clone()), Words::new(Mixed::text(b"second"))) };

    // SAFETY: the function gives one holder.
    let read = unsafe { sharp_shared_get(ManuallyDrop::new(one)).take() };
    assert!(matches!(read, Mixed::String(text) if &*text == b"second"));
    assert!(matches!(two.get(), Mixed::String(text) if &*text == b"second"));
}

#[test]
fn a_shared_value_s_word_and_tag_follow_the_header() {
    let shared = Shared::new(Mixed::Int(7));
    // SAFETY: a `Shared` is the one pointer to its object, whose header the two words follow.
    let words = unsafe {
        let object = std::mem::transmute_copy::<Shared, *const u64>(&shared);

        [object.add(2).read(), object.add(3).read()]
    };

    assert_eq!(words, [7, 2]);
}
