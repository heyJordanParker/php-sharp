use sharp_runtime::console::ob_get_clean;
use sharp_runtime::console::ob_start;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::Key;
use sharp_runtime::value::Text;
use sharp_runtime::var::print_r;
use sharp_runtime::var::serialize;
use sharp_runtime::var::var_dump;
use sharp_runtime::var::var_export;

fn nested() -> Mixed {
    let inner = Array::list([Mixed::Float(1.0), Mixed::Null]);
    Mixed::Array(Array::list([Mixed::Bool(true), Mixed::Array(inner), Mixed::text(b"a'\0")]))
}

#[test]
fn serialize_writes_every_int_and_length_whole() {
    let value = Mixed::Array(Array::list([i64::MIN, -10, 0, 9, i64::MAX].map(Mixed::Int)));
    let stored = "a:5:{i:0;i:-9223372036854775808;i:1;i:-10;i:2;i:0;i:3;i:9;i:4;i:9223372036854775807;}";
    assert_eq!(serialize(&value), stored.as_bytes());
    let long = "a".repeat(100);
    assert_eq!(serialize(&Mixed::text(long.as_bytes())), format!("s:100:\"{long}\";").as_bytes());
}

#[test]
fn serialize_writes_keys_and_lengths_of_every_number_of_digits() {
    let list = Mixed::Array(Array::list(std::iter::repeat_n(Mixed::Null, 1001)));
    let entries: String = (0..1001).map(|at| ["i:", &at.to_string(), ";N;"].concat()).collect();
    assert_eq!(serialize(&list), format!("a:1001:{{{entries}}}").as_bytes());
    for length in [0, 9, 10, 99, 100] {
        let text = "a".repeat(length);
        assert_eq!(serialize(&Mixed::text(text.as_bytes())), format!("s:{length}:\"{text}\";").as_bytes());
    }
}

#[test]
fn serialize_writes_phps_stored_form() {
    assert_eq!(serialize(&nested()), b"a:3:{i:0;b:1;i:1;a:2:{i:0;d:1;i:1;N;}i:2;s:3:\"a'\0\";}");
}

#[test]
fn var_export_writes_phps_code() {
    let written = "array (\n  0 => true,\n  1 => \n  array (\n    0 => 1.0,\n    1 => NULL,\n  ),\n  2 => 'a\\\'' . \"\\0\" . '',\n)";
    assert_eq!(var_export(&nested(), true), Some(written.as_bytes().to_vec()));
}

#[test]
fn var_dump_writes_each_type_as_php_does() {
    let mut array = Array::new();
    array.insert(Key::Text(Text::new(b"x".to_vec())), Mixed::Array(Array::list([Mixed::text(b"a\0b")])));
    array.insert(Key::Word(5), Mixed::Float(1.0));
    array.insert(Key::Word(6), Mixed::Array(Array::new()));
    array.insert(Key::Word(7), Mixed::Bool(false));
    array.insert(Key::Word(8), Mixed::Null);
    ob_start();
    var_dump(&Mixed::Array(array));
    let written = "array(5) {\n  [\"x\"]=>\n  array(1) {\n    [0]=>\n    string(3) \"a\0b\"\n  }\n  [5]=>\n  float(1)\n\
                   \x20 [6]=>\n  array(0) {\n  }\n  [7]=>\n  bool(false)\n  [8]=>\n  NULL\n}\n";
    assert_eq!(ob_get_clean(), Some(written.as_bytes().to_vec()));
}

#[test]
fn print_r_writes_each_value_as_php_does() {
    let written = "Array\n(\n    [0] => 1\n    [1] => Array\n        (\n            [0] => 1\n            [1] => \n        )\n\n\
                   \x20   [2] => a'\0\n)\n";
    assert_eq!(print_r(&nested(), true), Some(written.as_bytes().to_vec()));
    assert_eq!(print_r(&Mixed::Array(Array::new()), true), Some(b"Array\n(\n)\n".to_vec()));
    assert_eq!(print_r(&Mixed::Bool(false), true), Some(Vec::new()));
    assert_eq!(print_r(&Mixed::Float(0.1), true), Some(b"0.1".to_vec()));
    ob_start();
    assert_eq!(print_r(&Mixed::Int(-3), false), None);
    assert_eq!(ob_get_clean(), Some(b"-3".to_vec()));
}

#[test]
fn unserialize_reads_and_refuses_as_php_does() {
    let mut warned = Vec::new();
    let mut read = |text: &str| {
        let value = sharp_runtime::var::unserialize(text.as_bytes(), &mut |message| warned.push(message.to_owned()));
        value.map(|value| String::from_utf8_lossy(&sharp_runtime::var::serialize(&value)).into_owned())
    };

    for held in ["N;", "b:1;", "i:-7;", "d:1.5;", "s:3:\"a;b\";", "a:2:{i:0;s:1:\"x\";s:1:\"k\";a:0:{}}"] {
        assert_eq!(read(held), Ok(held.to_owned()));
    }
    for refused in ["s:13:\"abc\";", "a:10:{}", "a:1:{d:1;i:1;}", ""] {
        assert_eq!(read(refused), Ok("b:0;".to_owned()));
    }
    let why = |what: &str| Err((b"Error".as_slice(), format!("unserialize() of {what} is not answered yet")));
    let generator = Err((b"Exception".as_slice(), "Unserialization of 'Generator' is not allowed".to_owned()));
    assert_eq!(read("O:9:\"Generator\":0:{}"), generator);
    assert_eq!(read("C:9:\"Generator\":0:{}"), generator);
    assert_eq!(read("O:8:\"stdClass\":0:{}"), why("an object of stdClass"));
    // Entries that are one reference are one again, also inside the array they refer to.
    for held in ["a:2:{i:0;i:1;i:1;R:2;}", "a:1:{i:0;a:1:{i:0;R:2;}}", "a:2:{i:0;a:1:{i:0;i:5;}i:1;R:3;}"] {
        assert_eq!(read(held), Ok(held.to_owned()));
    }
    // A number that names no value, and an `r:` that names no object.
    for refused in ["a:2:{i:0;i:1;i:1;R:9;}", "a:2:{i:0;i:1;i:1;r:2;}"] {
        assert_eq!(read(refused), Ok("b:0;".to_owned()));
    }
    assert_eq!(
        warned,
        [
            "unserialize(): Error at offset 2 of 11 bytes",
            "unserialize(): Error at offset 6 of 7 bytes",
            "unserialize(): Error at offset 9 of 14 bytes",
            "unserialize(): Error at offset 0 of 0 bytes",
            "unserialize(): Error at offset 17 of 22 bytes",
            "unserialize(): Error at offset 17 of 22 bytes",
        ]
    );
}
