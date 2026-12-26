use std::ffi::c_void;

use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names;
use sharp_runtime::names::Words;
use sharp_runtime::value::Text;

fn text(bytes: &[u8]) -> Mixed {
    Mixed::String(Text::new(bytes.to_vec()))
}

fn call(method: &[u8], values: Vec<Mixed>) -> Mixed {
    let words: Vec<Words> = values.into_iter().map(Words::new).collect();

    // SAFETY: a call gives one holder of its answer.
    unsafe { names::call_method(method, &words, b"").take() }
}

unsafe extern "C" fn flags(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Array(Array::list(std::iter::empty())))
}

unsafe extern "C" fn entries(_: *const c_void, _: *const Words, _: usize) -> Words {
    let held = Mixed::Array(Array::list([Mixed::Int(5), Mixed::Int(7)].into_iter()));

    Words::new(Mixed::Array(Array::list(std::iter::once(held))))
}

fn declare(class: &[u8], attribute: &[u8], call: names::Call) {
    let written = |bytes: &[u8]| Text::new(bytes.to_vec());
    sharp_runtime::reflection::sharp_declare_attribute(
        written(class),
        written(b"class"),
        written(b""),
        0,
        written(attribute),
        call,
        std::ptr::null(),
    );
}

/// PHP 8.5 gives each of these for `#[ArrayObject([5, 7])] class Page`, where `ArrayObject` is an attribute.
#[test]
fn an_attribute_of_a_class_is_read_and_made() {
    declare(b"ArrayObject", b"Attribute", flags);
    declare(b"ReflectionObject", b"ArrayObject", entries);
    // SAFETY: the call gives one holder.
    let class = unsafe { names::new(b"ReflectionClass", &[Words::new(text(b"ReflectionObject"))]).take() };

    let Mixed::Array(all) = call(b"getAttributes", vec![class]) else {
        panic!("getAttributes gives an array");
    };
    let attributes: Vec<Mixed> = all.iter().map(|(_, value)| value).collect();
    assert_eq!(attributes.len(), 1);

    let attribute = attributes[0].clone();
    assert!(matches!(call(b"getName", vec![attribute.clone()]), Mixed::String(name) if &*name == b"ArrayObject"));
    assert!(matches!(call(b"getTarget", vec![attribute.clone()]), Mixed::Int(1)));
    assert!(matches!(call(b"isRepeated", vec![attribute.clone()]), Mixed::Bool(false)));
    let made = call(b"newInstance", vec![attribute]);
    assert!(matches!(call(b"count", vec![made]), Mixed::Int(2)));
}
