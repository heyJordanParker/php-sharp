//! Two threads of one process that declare one class name.

#![allow(clippy::panic_in_result_fn)]

fn declares(parent: &'static str, other: &'static str) -> Vec<String> {
    let text = format!(
        "class Bag extends {parent} {{}} $bag = new Bag(); \
         echo $bag instanceof {parent} ? 'yes' : 'no', ' ', $bag instanceof {other} ? 'yes' : 'no';"
    );
    let mut wrong = Vec::new();
    for _ in 0..500 {
        let mut output = Vec::new();
        match mago_native::eval::run(text.as_bytes(), &mut output) {
            Ok(_) if output == b"yes no" => {}
            Ok(_) => wrong.push(String::from_utf8_lossy(&output).into_owned()),
            Err(error) => wrong.push(error.to_string()),
        }
    }

    wrong
}

/// One thread declares the class `Bag` again and again, as the control of the test below.
#[test]
fn one_thread_that_declares_a_class_name_again_keeps_its_parent() {
    let wrong = declares("ArrayObject", "ArrayIterator");

    assert!(wrong.is_empty(), "{} of 500 runs printed something else: {:?}", wrong.len(), &wrong[..wrong.len().min(3)]);
}

/// Two threads of one process declare the class `Bag` under another parent each, as two of these tests do at once.
#[test]
fn two_threads_that_declare_one_class_name_keep_their_own_parents() {
    let objects = std::thread::Builder::new().name("objects".into()).spawn(|| declares("ArrayObject", "ArrayIterator"));
    let iterators =
        std::thread::Builder::new().name("iterators".into()).spawn(|| declares("ArrayIterator", "ArrayObject"));
    let mut wrong = objects.unwrap().join().unwrap();
    wrong.extend(iterators.unwrap().join().unwrap());

    assert!(
        wrong.is_empty(),
        "{} of 1000 runs printed something else: {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(3)]
    );
}
