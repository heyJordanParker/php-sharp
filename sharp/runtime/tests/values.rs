//! The values a test with a parameter runs on, and how a value that fails one is made smaller.

use sharp_runtime::values::{Constants, Type, Value, smaller, value};

const ANY_INT: Type = Type::Int { min: i64::MIN, max: i64::MAX };
const ANY_FLOAT: Type = Type::Float { min: None, max: None };

fn tried(of: &Type, count: u64, constants: &Constants, seed: u64) -> Vec<Value> {
    (0..count).map(|index| value(of, index, constants, seed)).collect()
}

/// Makes `failing` smaller as `sharp test` does, taking the first smaller value that still fails, at most 500 tries.
fn smallest(of: &Type, mut failing: Value, fails: impl Fn(&Value) -> bool) -> Value {
    let mut tries = 0;
    'smaller: while tries < 500 {
        for candidate in smaller(of, &failing) {
            tries += 1;
            if fails(&candidate) {
                failing = candidate;
                continue 'smaller;
            }
        }
        break;
    }
    failing
}

fn first_failing(of: &Type, constants: &Constants, fails: impl Fn(&Value) -> bool) -> Value {
    let Some(failing) = tried(of, 100, constants, 1).into_iter().find(|value| fails(value)) else {
        panic!("none of 100 values fails")
    };
    failing
}

fn text(value: &str) -> Value {
    Value::String(value.to_string())
}

#[test]
fn the_plain_values_come_first() {
    let none = Constants::default();
    assert_eq!(tried(&ANY_INT, 3, &none, 1), [Value::Int(0), Value::Int(1), Value::Int(-1)]);
    assert_eq!(value(&Type::String, 0, &none, 1), text(""));
    assert_eq!(value(&Type::List(Box::new(ANY_INT)), 0, &none, 1), Value::List(Vec::new()));
    assert_eq!(value(&Type::Nullable(Box::new(ANY_INT)), 0, &none, 1), Value::Null);
}

#[test]
fn the_ends_of_a_range_and_the_constants_come_with_their_neighbors() {
    let constants = Constants { ints: vec![700], ..Constants::default() };
    let values = tried(&Type::Int { min: 10, max: 20_000 }, 20, &constants, 1);
    for expected in [10, 11, 20_000, 19_999, 699, 700, 701] {
        assert!(values.contains(&Value::Int(expected)), "{expected} isn't tried: {values:?}");
    }
    let values = tried(&ANY_INT, 30, &Constants::default(), 1);
    assert!(values.contains(&Value::Int(i64::MAX)) && values.contains(&Value::Int(i64::MIN)));

    let constants = Constants { texts: vec!["1234".to_string()], ..Constants::default() };
    let values = tried(&Type::String, 20, &constants, 1);
    assert!(values.contains(&text("1234")) && values.contains(&text("123")) && values.contains(&text("1234a")));
}

#[test]
fn every_value_is_in_the_range_and_the_same_on_every_run() {
    let none = Constants::default();
    let cents = Type::Int { min: 0, max: 1_000_000 };
    let price = Type::Float { min: Some(0.0f64.next_up()), max: None };
    let share = Type::Float { min: Some(-1.0), max: Some(1.0) };
    for index in 0..10_000 {
        let Value::Int(cents_value) = value(&cents, index, &none, 7) else { panic!("an int") };
        assert!((0..=1_000_000).contains(&cents_value), "{cents_value}");
        let Value::Float(price_value) = value(&price, index, &none, 7) else { panic!("a float") };
        assert!(price_value > 0.0, "{price_value}");
        let Value::Float(share_value) = value(&share, index, &none, 7) else { panic!("a float") };
        assert!((-1.0..=1.0).contains(&share_value), "{share_value}");
    }
    let every = [cents, price, share, ANY_FLOAT, Type::String, Type::Bool];
    for of in every {
        // Compared as text, since not-a-number equals nothing.
        assert_eq!(format!("{:?}", tried(&of, 10_000, &none, 7)), format!("{:?}", tried(&of, 10_000, &none, 7)));
    }
    assert_ne!(tried(&ANY_INT, 100, &none, 7), tried(&ANY_INT, 100, &none, 8));
}

#[test]
fn a_float_is_tried_as_infinity_and_not_a_number() {
    let none = Constants::default();
    let values = tried(&ANY_FLOAT, 30, &none, 1);
    assert!(values.iter().any(|value| matches!(value, Value::Float(float) if float.is_nan())));
    assert!(values.contains(&Value::Float(f64::INFINITY)));

    // `when price > 0.0` on a method that halves its price.
    let price = Type::Float { min: Some(0.0f64.next_up()), max: None };
    let fails = |value: &Value| matches!(value, Value::Float(float) if float / 2.0 >= *float);
    let failing = first_failing(&price, &none, fails);
    assert_eq!(smallest(&price, failing, fails), Value::Float(f64::INFINITY));
}

#[test]
fn a_failing_int_and_text_are_made_as_small_as_they_fail() {
    let none = Constants::default();
    let fails = |value: &Value| matches!(value, Value::Int(cents) if *cents > 700);
    assert_eq!(smallest(&ANY_INT, Value::Int(i64::MAX), fails), Value::Int(701));
    let failing = first_failing(&ANY_INT, &none, fails);
    assert_eq!(smallest(&ANY_INT, failing, fails), Value::Int(701));

    let fails = |value: &Value| matches!(value, Value::String(name) if name.chars().count() >= 3);
    let failing = first_failing(&Type::String, &none, fails);
    assert_eq!(smallest(&Type::String, failing, fails), text("aaa"));
    assert_eq!(smallest(&Type::String, text("Ω long name, 中 and é"), fails), text("aaa"));
}

#[test]
fn a_list_of_steps_is_made_the_shortest_that_fails() {
    // enum Step { case Buy; case Refund; case Cancel; }, on a shop that puts a cancelled refund back twice.
    let steps = Type::List(Box::new(Type::Enum(vec![Vec::new(), Vec::new(), Vec::new()])));
    let step = |case| Value::Enum(case, Vec::new());
    let fails = |value: &Value| {
        let Value::List(steps) = value else { return false };
        let mut wanted = [step(0), step(1), step(2)].into_iter().peekable();
        for found in steps {
            wanted.next_if_eq(found);
        }
        wanted.peek().is_none()
    };
    let failing = first_failing(&steps, &Constants::default(), fails);
    assert_eq!(smallest(&steps, failing, fails), Value::List(vec![step(0), step(1), step(2)]));
}

#[test]
fn a_case_that_carries_data_gets_values_for_it() {
    // enum Step { case Buy(int id); case Cancel; }
    let step = Type::Enum(vec![vec![Type::Int { min: 1, max: 9 }], Vec::new()]);
    let none = Constants::default();
    assert_eq!(value(&step, 0, &none, 1), Value::Enum(0, vec![Value::Int(1)]));
    assert!(tried(&step, 10, &none, 1).contains(&Value::Enum(1, Vec::new())));
    for found in tried(&step, 1_000, &none, 1) {
        match found {
            Value::Enum(0, fields) => assert!(matches!(fields[..], [Value::Int(1..=9)]), "{fields:?}"),
            Value::Enum(1, fields) => assert!(fields.is_empty()),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn a_map_and_a_set_hold_each_key_once_and_a_tuple_holds_each_type() {
    let none = Constants::default();
    let small = Type::Int { min: 0, max: 3 };
    let map = Type::Map(Box::new(small.clone()), Box::new(Type::Bool));
    let set = Type::Set(Box::new(small.clone()));
    let tuple = Type::Tuple(vec![small, Type::String]);
    for index in 0..1_000 {
        let Value::Map(entries) = value(&map, index, &none, 3) else { panic!("a map") };
        for (at, (key, _)) in entries.iter().enumerate() {
            assert!(entries[..at].iter().all(|(earlier, _)| earlier != key), "{entries:?}");
        }
        let Value::Set(members) = value(&set, index, &none, 3) else { panic!("a set") };
        for (at, member) in members.iter().enumerate() {
            assert!(!members[..at].contains(member), "{members:?}");
        }
        let found = value(&tuple, index, &none, 3);
        assert!(matches!(&found, Value::Tuple(fields) if matches!(fields[..], [Value::Int(0..=3), Value::String(_)])));
    }
    let fails = |value: &Value| matches!(value, Value::Set(members) if members.len() >= 2);
    let failing = first_failing(&set, &none, fails);
    assert_eq!(smallest(&set, failing, fails), Value::Set(vec![Value::Int(0), Value::Int(1)]));
}
