#![allow(clippy::expect_used)]

use pretty_assertions::assert_eq;
use serde_json::json;

fn read(text: &str) -> serde_json::Value {
    serde_json::to_value(sharp_yaml::read(text).expect("a document")).expect("a value")
}

fn refused(text: &str) -> String {
    sharp_yaml::read(text).expect_err("a refusal").to_string()
}

#[test]
fn a_plain_scalar_is_read_by_the_core_schema() {
    let read = read("[no, on, yes, true, NULL, ~, 7, 0x1F, 0o7, 1.5, 1e3, '7', \"true\", 1_000, 2026-01-02]");

    assert_eq!(
        read,
        json!(["no", "on", "yes", true, null, null, 7, 31, 7, 1.5, 1000.0, "7", "true", "1_000", "2026-01-02"])
    );
}

#[test]
fn an_alias_stands_for_its_anchors_value() {
    assert_eq!(read("a: &a [1, 2]\nb: *a\n"), json!({"a": [1, 2], "b": [1, 2]}));
}

#[test]
fn a_refusal_names_the_line_and_column() {
    assert_eq!(refused("a: 1\n---\nb: 2\n"), "2:1: a second document starts here, and one is read");
    assert_eq!(refused("? [a]\n: 1\n"), "1:3: a key that is a list or a map");
    assert_eq!(
        refused("a: !!binary aGk=\n"),
        "1:4: the tag 'tag:yaml.org,2002:binary' is outside YAML 1.2's core schema"
    );
    assert_eq!(refused("a: 1\na: 2\n"), "2:1: the key 'a' is written twice");
    assert_eq!(refused("1: a\n'1': b\n"), "2:1: the key '1' is written twice");
    let long = (0..20).fold(String::new(), |mut long, key| {
        long.push('k');
        long.push_str(&key.to_string());
        long.push_str(": 1\n");
        long
    });
    assert_eq!(refused(&format!("{long}k3: 2\n")), "21:1: the key 'k3' is written twice");
    assert_eq!(refused(&format!("{long}k19: 2\n")), "21:1: the key 'k19' is written twice");
}

#[test]
fn aliases_that_grow_past_the_limit_are_refused() {
    let mut text = "a0: &a0 [x, x, x, x, x, x, x, x, x, x]\n".to_owned();
    for level in 1..8 {
        let held = vec![format!("*a{}", level - 1); 10].join(", ");
        text.extend([format!("a{level}: &a{level} [{held}]\n")]);
    }

    assert!(refused(&text).ends_with("holds more than 10000000 values, its aliases included"));
}

#[test]
fn writes_a_block_document_that_quotes_only_what_would_read_as_something_else() {
    let lock = serde_json::json!({
        "version": 1,
        "packages": [{"composer": "a/b", "version": "1.0", "features": [], "require": {"php": ">=8.1", "c/d": "*"}}],
        "others": ["3.0.2", "yes", "007", "true", "a: b", "it's", "h1:x="],
        "a:": {}
    });

    assert_eq!(
        sharp_yaml::write(&lock),
        "version: 1\npackages:\n- composer: a/b\n  version: '1.0'\n  features: []\n  require:\n    \
         php: '>=8.1'\n    c/d: '*'\nothers:\n- 3.0.2\n- yes\n- '007'\n- 'true'\n- 'a: b'\n- it's\n\
         - h1:x=\n'a:': {}\n"
    );
}
