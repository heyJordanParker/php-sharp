use std::ffi::c_void;

use sharp_runtime::bcmath;
use sharp_runtime::defined;
use sharp_runtime::library;
use sharp_runtime::mbstring;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Visibility;
use sharp_runtime::names::Words;
use sharp_runtime::value::Key;

/// Gives the number its context is.
unsafe extern "C" fn number(context: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Int(context.addr() as i64))
}

fn declare(class: &[u8], name: &[u8], visibility: Visibility, value: usize, case: bool) {
    names::declare_constant(class, name, visibility, class, case, number, std::ptr::without_provenance(value));
}

fn int(name: &[u8]) -> Option<i64> {
    match defined::find(name) {
        Some(Mixed::Int(value)) => Some(value),
        _ => None,
    }
}

/// PHP 8.5 answers so for these classes.
#[test]
fn a_class_constant_is_found_by_name_through_parents_and_interfaces() {
    declare(b"Paid", b"RATE", Visibility::Public, 2, false);
    declare(b"Base", b"KIND", Visibility::Public, 3, false);
    declare(b"Base", b"SECRET", Visibility::Private, 4, false);
    declare(b"Base", b"HALF", Visibility::Protected, 5, false);
    names::declare_class(b"Order", std::ptr::without_provenance(64), None, std::ptr::null(), b"Base", &[]);
    names::declare_interfaces(b"Order", &[b"Paid".to_vec()]);
    declare(b"Order", b"PAID", Visibility::Public, 1, true);

    assert_eq!(int(b"Order::PAID"), Some(1));
    assert_eq!(int(b"order::KIND"), Some(3));
    assert_eq!(int(b"\\Order::RATE"), Some(2));
    assert_eq!(int(b"Order::paid"), None);
    assert_eq!(int(b"Order::HALF"), None);
    assert_eq!(int(b"Nope::X"), None);
    assert!(names::class_constant(b"Order", b"SECRET").is_none());
    assert!(names::class_constant(b"Base", b"SECRET").is_some());
    assert_eq!(names::class_constant(b"Order", b"PAID").map(|found| found.case), Some(true));
}

/// PHP reads a private constant from its own class alone, by `self` too.
#[test]
fn a_class_constant_is_reached_as_the_calling_class_reaches_it() {
    declare(b"Vault", b"SECRET", Visibility::Private, 7, false);
    declare(b"Vault", b"HALF", Visibility::Protected, 8, false);
    names::declare_class(b"Safe", std::ptr::without_provenance(128), None, std::ptr::null(), b"Vault", &[]);

    let from = |class: &[u8], name: &[u8]| names::calling_at(b"page.php", 1, class, class, || int(name));
    assert_eq!(from(b"Vault", b"Vault::SECRET"), Some(7));
    assert_eq!(from(b"Vault", b"self::SECRET"), Some(7));
    assert_eq!(from(b"Vault", b"static::HALF"), Some(8));
    assert_eq!(from(b"Safe", b"parent::HALF"), Some(8));
    assert_eq!(from(b"Safe", b"Vault::SECRET"), None);
    assert_eq!(from(b"", b"Vault::SECRET"), None);
}

#[test]
fn an_interface_and_a_trait_are_no_classes() {
    names::declare_interface(b"Kinds\\Sized", &[]);
    names::declare_trait(b"Kinds\\Counts");

    assert!(names::is_interface(b"kinds\\sized"));
    assert!(names::is_trait(b"Kinds\\Counts"));
    assert!(!names::is_class(b"Kinds\\Sized"));
    assert!(!names::is_class(b"Kinds\\Counts"));
}

/// What the function of a row's number gives.
fn by_row(number: u32, arguments: Vec<Mixed>) -> Mixed {
    let words: Vec<Words> = arguments.into_iter().map(Words::new).collect();
    // SAFETY: the words hold one holder of each argument.
    let returned = unsafe { library::sharp_library_row(number, words.as_ptr(), words.len()) };
    // SAFETY: the entry gave these words, whose holder nothing took.
    unsafe { returned.take() }
}

#[test]
fn a_function_runs_by_the_number_of_its_row() {
    let number = |name: &[u8]| library::row(name).unwrap_or(u32::MAX);

    assert!(matches!(by_row(number(b"STRLEN"), vec![Mixed::text(b"sharp")]), Mixed::Int(5)));
    let replaced = vec![Mixed::text(b"a"), Mixed::text(b"b"), Mixed::text(b"aa"), Mixed::Null];
    let Mixed::Array(left) = by_row(number(b"&str_replace"), replaced) else {
        unreachable!("a writing row gives a list");
    };
    assert_eq!(left.len(), 5);
    assert_eq!(library::row(b"&strlen"), None);
    assert_eq!(library::row(b"no_such_function"), None);
}

#[test]
fn an_array_keeps_phps_internal_pointer() {
    let held = |array: &Array| array.current().map(|(_, value)| value);
    let is = |found: Option<Mixed>, wanted: i64| matches!(found, Some(Mixed::Int(value)) if value == wanted);
    let mut array = Array::list([1, 2, 3].map(Mixed::Int));

    assert!(is(held(&array), 1));
    array.seek_last();
    assert!(is(held(&array), 3));
    array.forward();
    assert!(held(&array).is_none());
    array.backward();
    assert!(held(&array).is_none());
    array.push(Mixed::Int(4));
    assert!(is(held(&array), 4));
    array.rewind();
    array.forward();
    let copy = array.clone();
    assert!(array.remove(&Key::Word(1)));
    assert!(is(held(&array), 3));
    assert!(is(held(&copy), 2));
    array.backward();
    array.backward();
    assert!(held(&array).is_none());
}

#[test]
fn bcdiv_and_bcmod_give_phps_digits() {
    let text = |answer: Result<Vec<u8>, bcmath::Refused>| answer.ok().and_then(|held| String::from_utf8(held).ok());
    let divided = |first: &str, second: &str, scale| text(bcmath::bcdiv(first.as_bytes(), second.as_bytes(), scale));
    let left = |first: &str, second: &str, scale| text(bcmath::bcmod(first.as_bytes(), second.as_bytes(), scale));

    assert_eq!(divided("1", "3", 5).as_deref(), Some("0.33333"));
    assert_eq!(divided("-10", "4", 0).as_deref(), Some("-2"));
    assert_eq!(divided("1", "0.001", 2).as_deref(), Some("1000.00"));
    assert_eq!(divided("-1", "1000", 2).as_deref(), Some("0.00"));
    assert_eq!(divided("0.000012", "1", 6).as_deref(), Some("0.000012"));
    assert_eq!(left("-10", "3", 0).as_deref(), Some("-1"));
    assert_eq!(left("10.5", "3.2", 2).as_deref(), Some("0.90"));
    assert_eq!(left("0.001", "1", 5).as_deref(), Some("0.00100"));
    assert!(matches!(bcmath::bcdiv(b"1", b"0.0", 2), Err(bcmath::Refused::ByZero(_))));
}

#[test]
fn numeric_entities_are_written_and_read_as_php_does() {
    let every = [[0x80, 0x10_ffff, 0, 0x1f_ffff]];
    let mut warn = |_: &str| {};
    let written = mbstring::mb_encode_numericentity("a\u{e9}".as_bytes(), &every, None, false, &mut warn);
    let read = mbstring::mb_decode_numericentity(b"&#233;&#x20AC;&#65;&#;&", &every, None, &mut warn);

    assert_eq!(written.ok().as_deref(), Some(b"a&#233;".as_slice()));
    assert_eq!(read.ok().as_deref(), Some("\u{e9}\u{20ac}&#65;&#;&".as_bytes()));
}
