use mago_word::word;

use mago_codex::ttype::atomic::array::key::ArrayKey;

#[test]
fn converts_canonical_integer_strings() {
    for (value, expected) in
        [("0", 0), ("22", 22), ("-22", -22), ("9223372036854775807", i64::MAX), ("-9223372036854775808", i64::MIN)]
    {
        assert_eq!(ArrayKey::from_string(word(value)), ArrayKey::Integer(expected));
    }
}

#[test]
fn preserves_noncanonical_integer_strings() {
    for value in ["00", "01", "-0", "+22", " 22", "22 ", "9223372036854775808", "-9223372036854775809"] {
        let value = word(value);

        assert_eq!(ArrayKey::from_string(value), ArrayKey::String(value));
    }
}
