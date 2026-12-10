use mago_text_edit::*;

#[test]
fn test_apply_single() {
    let mut editor = TextEditor::new(b"hello world");
    editor.apply(TextEdit::replace(0..5, "hi"), None::<fn(&[u8]) -> bool>);
    assert_eq!(editor.finish(), b"hi world");
}

#[test]
fn test_checker_fail() {
    let mut editor = TextEditor::new(b"abc");
    // Fail if length of result > 10 (it won't be, so this passes check logic is inverted? No.)
    // Checker logic: return TRUE if valid.
    let res = editor.apply(TextEdit::delete(0..1), Some(|s: &[u8]| s.len() > 10));
    // "bc" len is 2. 2 > 10 is false. Checker returns false.
    assert_eq!(res, ApplyResult::Rejected);
    assert_eq!(editor.finish(), b"abc"); // Unchanged
}

#[test]
fn test_overlap_search() {
    let mut editor = TextEditor::new(b"0123456789");
    editor.apply(TextEdit::replace(2..4, "x"), None::<fn(&[u8]) -> bool>); // 2,3

    // Try edit at 3..5 (Overlaps 2..4)
    assert_eq!(editor.apply(TextEdit::replace(3..5, "y"), None::<fn(&[u8]) -> bool>), ApplyResult::Overlap);

    // Try edit at 1..3 (Overlaps 2..4)
    assert_eq!(editor.apply(TextEdit::replace(1..3, "y"), None::<fn(&[u8]) -> bool>), ApplyResult::Overlap);

    // Try edit at 4..5 (Safe)
    assert_eq!(editor.apply(TextEdit::replace(4..5, "y"), None::<fn(&[u8]) -> bool>), ApplyResult::Applied);

    assert_eq!(editor.finish(), b"01xy56789");
}

#[test]
fn test_batch_apply_ordering() {
    let mut editor = TextEditor::new(b"abcdef");

    // Batch with mixed order inputs
    let batch = vec![
        TextEdit::replace(4..5, "E"), // e -> E
        TextEdit::replace(0..1, "A"), // a -> A
    ];

    editor.apply_batch(batch, None::<fn(&[u8]) -> bool>);
    assert_eq!(editor.finish(), b"AbcdEf");
}

#[test]
fn test_safety_default_is_safe() {
    let edit = TextEdit::replace(0..1, b"x");
    assert_eq!(edit.safety, Safety::Safe);
}

#[test]
fn test_with_safety_builder() {
    let edit = TextEdit::replace(0..1, b"x").with_safety(Safety::Unsafe);
    assert_eq!(edit.safety, Safety::Unsafe);

    let edit = TextEdit::delete(0..1).with_safety(Safety::PotentiallyUnsafe);
    assert_eq!(edit.safety, Safety::PotentiallyUnsafe);
}

#[test]
fn test_safety_threshold_safe_mode() {
    let mut editor = TextEditor::with_safety(b"hello world", Safety::Safe);

    // Safe edit should be accepted
    let res = editor.apply(TextEdit::replace(0..5, b"hi"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    // PotentiallyUnsafe edit should be rejected
    let res = editor
        .apply(TextEdit::replace(6..11, b"there").with_safety(Safety::PotentiallyUnsafe), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::PotentiallyUnsafe);

    // Unsafe edit should be rejected
    let res = editor.apply(TextEdit::replace(6..11, b"there").with_safety(Safety::Unsafe), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Unsafe);

    assert_eq!(editor.finish(), b"hi world"); // Only safe edit applied
}

#[test]
fn test_safety_threshold_potentially_unsafe_mode() {
    let mut editor = TextEditor::with_safety(b"hello world", Safety::PotentiallyUnsafe);

    // Safe edit should be accepted
    let res = editor.apply(TextEdit::replace(0..5, "hi"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    // PotentiallyUnsafe edit should be accepted
    let res = editor
        .apply(TextEdit::replace(6..11, "there").with_safety(Safety::PotentiallyUnsafe), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"hi there");
}

#[test]
fn test_safety_threshold_unsafe_mode() {
    let mut editor = TextEditor::with_safety(b"hello world", Safety::Unsafe);

    // All safety levels should be accepted
    let res = editor.apply(TextEdit::replace(0..1, b"H"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    let res =
        editor.apply(TextEdit::replace(1..2, b"E").with_safety(Safety::PotentiallyUnsafe), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    let res = editor.apply(TextEdit::replace(2..3, b"L").with_safety(Safety::Unsafe), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"HELlo world");
}

#[test]
fn test_batch_safety_rejection() {
    let mut editor = TextEditor::with_safety(b"hello", Safety::Safe);

    // Batch with one unsafe edit should reject entire batch
    let batch = vec![
        TextEdit::replace(0..1, "H"),                             // Safe
        TextEdit::replace(1..2, "E").with_safety(Safety::Unsafe), // Unsafe - should cause rejection
    ];

    let res = editor.apply_batch(batch, None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Unsafe);

    // Original text unchanged
    assert_eq!(editor.finish(), b"hello");
}

#[test]
fn test_safety_ordering() {
    // Test that Safety enum orders correctly (Safe < PotentiallyUnsafe < Unsafe)
    assert!(Safety::Safe < Safety::PotentiallyUnsafe);
    assert!(Safety::PotentiallyUnsafe < Safety::Unsafe);
    assert!(Safety::Safe < Safety::Unsafe);
}

#[test]
fn test_insert_at_start_of_replace_applies_before_replacement() {
    let mut editor = TextEditor::new(b"0123456789");

    let res = editor.apply(TextEdit::replace(2..8, "replaced"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    let res = editor.apply(TextEdit::insert(2, "inserted"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"01insertedreplaced89");
}

#[test]
fn test_insert_after_replace_at_different_offset() {
    let mut editor = TextEditor::new(b"0123456789");

    let res = editor.apply(TextEdit::replace(2..5, "ABC"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    let res = editor.apply(TextEdit::insert(6, "X"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"01ABC5X6789");
}

#[test]
fn test_insert_at_start_of_replace_coexists() {
    let mut editor = TextEditor::new(b"0123456789");

    let res = editor.apply(TextEdit::replace(2..5, "ABC"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    let res = editor.apply(TextEdit::insert(2, "X"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"01XABC56789");
}

#[test]
fn test_batch_insert_and_replace_at_same_offset_coexist() {
    let mut editor = TextEditor::new(b"0123456789");

    let batch = vec![
        TextEdit::insert(2, "inserted"), // insert at 2
        TextEdit::replace(2..5, "ABC"),  // replace starting at 2
    ];

    let res = editor.apply_batch(batch, None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);

    assert_eq!(editor.finish(), b"01insertedABC56789");
}

#[test]
fn test_multiple_inserts_at_same_offset_stack_in_insertion_order() {
    let mut editor = TextEditor::new(b"ABC");
    let batch = vec![TextEdit::insert(0, "X"), TextEdit::insert(0, "Y"), TextEdit::insert(0, "Z")];
    let res = editor.apply_batch(batch, None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);
    assert_eq!(editor.finish(), b"XYZABC");
}

#[test]
fn test_insert_at_end_of_replace_applies_after_replacement() {
    let mut editor = TextEditor::new(b"0123456789");
    let res = editor.apply(TextEdit::replace(2..5, "ABC"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);
    let res = editor.apply(TextEdit::insert(5, "X"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);
    assert_eq!(editor.finish(), b"01ABCX56789");
}

#[test]
fn test_insert_inside_replace_overlaps() {
    let mut editor = TextEditor::new(b"0123456789");
    let res = editor.apply(TextEdit::replace(2..8, "ABCDEF"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);
    let res = editor.apply(TextEdit::insert(5, "X"), None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Overlap);
}

#[test]
fn test_issue_828_regression_both_edits_apply_correctly() {
    let mut editor = TextEditor::new(b"function ($v) { return $v; }");
    let batch = vec![TextEdit::insert(0, "static "), TextEdit::replace(0..8, "fn")];
    let res = editor.apply_batch(batch, None::<fn(&[u8]) -> bool>);
    assert_eq!(res, ApplyResult::Applied);
    assert_eq!(editor.finish(), b"static fn ($v) { return $v; }");
}

#[test]
fn test_checker_simulation_matches_final_output_for_stacked_inserts() {
    let mut editor = TextEditor::new(b"ABC");
    editor.apply(TextEdit::insert(0, b"X"), None::<fn(&[u8]) -> bool>);

    let simulated: std::cell::RefCell<Option<Vec<u8>>> = std::cell::RefCell::new(None);
    let checker = |s: &[u8]| {
        *simulated.borrow_mut() = Some(s.to_vec());
        true
    };
    let batch = vec![TextEdit::insert(0, b"Y")];
    assert_eq!(editor.apply_batch(batch, Some(checker)), ApplyResult::Applied);

    #[allow(clippy::expect_used)]
    let simulated = simulated.borrow().clone().expect("checker called");
    let final_str = editor.finish();
    assert_eq!(simulated, final_str);
    assert_eq!(final_str, b"XYABC");
}

#[test]
fn test_touching_non_empty_ranges_do_not_overlap() {
    let range1 = TextRange::new(0, 5);
    let range2 = TextRange::new(5, 10);
    assert!(!range1.overlaps(&range2));
    assert!(!range2.overlaps(&range1));
}

#[test]
fn test_insert_at_boundary_of_replace_does_not_overlap() {
    let insert_at_start = TextRange::new(5, 5);
    let insert_at_end = TextRange::new(10, 10);
    let replace_range = TextRange::new(5, 10);
    assert!(!insert_at_start.overlaps(&replace_range));
    assert!(!replace_range.overlaps(&insert_at_start));
    assert!(!insert_at_end.overlaps(&replace_range));
    assert!(!replace_range.overlaps(&insert_at_end));
}

#[test]
fn test_insert_inside_non_empty_range_overlaps() {
    let insert = TextRange::new(7, 7);
    let replace = TextRange::new(5, 10);
    assert!(insert.overlaps(&replace));
    assert!(replace.overlaps(&insert));
}

#[test]
fn test_two_empty_ranges_at_same_offset_do_not_overlap() {
    let a = TextRange::new(5, 5);
    let b = TextRange::new(5, 5);
    assert!(!a.overlaps(&b));
    assert!(!b.overlaps(&a));
}
