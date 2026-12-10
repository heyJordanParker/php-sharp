#![allow(clippy::unwrap_used)]
#![cfg(feature = "serde")]

use mago_formatter::settings::*;

#[test]
fn consistent_default() {
    let default_settings = FormatSettings::default();
    let default_deserialized: FormatSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(default_settings, default_deserialized);
}
