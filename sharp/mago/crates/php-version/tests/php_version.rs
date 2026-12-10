#![allow(clippy::unwrap_used)]

use mago_php_version::feature::Feature;

use mago_php_version::*;

#[test]
fn test_version() {
    let version = PHPVersion::new(7, 4, 0);
    assert_eq!(version.major(), 7);
    assert_eq!(version.minor(), 4);
    assert_eq!(version.patch(), 0);
}

#[test]
fn test_display() {
    let version = PHPVersion::new(7, 4, 0);
    assert_eq!(version.to_string(), "7.4.0");
}

#[test]
fn test_from_str_single_segment() {
    let v: PHPVersion = "7".parse().unwrap();
    assert_eq!(v.major(), 7);
    assert_eq!(v.minor(), 0);
    assert_eq!(v.patch(), 0);
    assert_eq!(v.to_string(), "7.0.0");
}

#[test]
fn test_from_str_two_segments() {
    let v: PHPVersion = "7.4".parse().unwrap();
    assert_eq!(v.major(), 7);
    assert_eq!(v.minor(), 4);
    assert_eq!(v.patch(), 0);
    assert_eq!(v.to_string(), "7.4.0");
}

#[test]
fn test_from_str_three_segments() {
    let v: PHPVersion = "8.1.2".parse().unwrap();
    assert_eq!(v.major(), 8);
    assert_eq!(v.minor(), 1);
    assert_eq!(v.patch(), 2);
    assert_eq!(v.to_string(), "8.1.2");
}

#[test]
fn test_from_str_invalid() {
    let err = "7.4.0.1".parse::<PHPVersion>().unwrap_err();
    assert_eq!(format!("{err}"), "Invalid version format, expected 'major.minor.patch'.");

    let err = "".parse::<PHPVersion>().unwrap_err();
    assert_eq!(format!("{err}"), "Invalid version format, expected 'major.minor.patch'.");

    let err = "foo.4.0".parse::<PHPVersion>().unwrap_err();
    assert_eq!(format!("{err}"), "Failed to parse integer component of version: invalid digit found in string.");

    let err = "7.foo.0".parse::<PHPVersion>().unwrap_err();
    assert_eq!(format!("{err}"), "Failed to parse integer component of version: invalid digit found in string.");

    let err = "7.4.foo".parse::<PHPVersion>().unwrap_err();
    assert_eq!(format!("{err}"), "Failed to parse integer component of version: invalid digit found in string.");
}

#[test]
fn test_is_supported_features_before_8() {
    let v_7_4_0 = PHPVersion::new(7, 4, 0);

    assert!(v_7_4_0.is_supported(Feature::NullCoalesceAssign));
    assert!(!v_7_4_0.is_supported(Feature::NamedArguments));

    assert!(v_7_4_0.is_supported(Feature::CallableInstanceMethods));
    assert!(v_7_4_0.is_supported(Feature::LegacyConstructor));
}

#[test]
fn test_is_supported_features_8_0_0() {
    let v_8_0_0 = PHPVersion::new(8, 0, 0);

    assert!(v_8_0_0.is_supported(Feature::NamedArguments));
    assert!(!v_8_0_0.is_supported(Feature::CallableInstanceMethods));
}

#[test]
fn test_is_deprecated_features() {
    let v_7_4_0 = PHPVersion::new(7, 4, 0);
    assert!(!v_7_4_0.is_deprecated(Feature::DynamicProperties));
    assert!(!v_7_4_0.is_deprecated(Feature::RequiredParameterAfterOptional));

    let v_8_0_0 = PHPVersion::new(8, 0, 0);
    assert!(v_8_0_0.is_deprecated(Feature::RequiredParameterAfterOptional));
    assert!(!v_8_0_0.is_deprecated(Feature::DynamicProperties));

    let v_8_2_0 = PHPVersion::new(8, 2, 0);
    assert!(v_8_2_0.is_deprecated(Feature::DynamicProperties));
}

#[cfg(feature = "serde")]
#[test]
fn test_serde_serialize() {
    let v_7_4_0 = PHPVersion::new(7, 4, 0);
    let json = serde_json::to_string(&v_7_4_0).unwrap();
    assert_eq!(json, "\"7.4.0\"");
}

#[cfg(feature = "serde")]
#[test]
fn test_serde_deserialize() {
    let json = "\"7.4.0\"";
    let v: PHPVersion = serde_json::from_str(json).unwrap();
    assert_eq!(v.major(), 7);
    assert_eq!(v.minor(), 4);
    assert_eq!(v.patch(), 0);

    let json = "\"7.4\"";
    let v: PHPVersion = serde_json::from_str(json).unwrap();
    assert_eq!(v.major(), 7);
    assert_eq!(v.minor(), 4);
    assert_eq!(v.patch(), 0);
}

#[cfg(feature = "serde")]
#[test]
fn test_serde_round_trip() {
    let original = PHPVersion::new(8, 1, 5);
    let serialized = serde_json::to_string(&original).unwrap();
    let deserialized: PHPVersion = serde_json::from_str(&serialized).unwrap();
    assert_eq!(original, deserialized);
    assert_eq!(serialized, "\"8.1.5\"");
}
