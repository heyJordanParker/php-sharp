use crate::fingerprint::fingerprint_code;

#[test]
fn test_property_access_vs_null_safe() {
    let regular = fingerprint_code("<?php $obj->prop;");
    let null_safe = fingerprint_code("<?php $obj?->prop;");

    assert_ne!(regular, null_safe);
}

#[test]
fn test_property_names_case_insensitive() {
    let lower = fingerprint_code("<?php $obj->prop;");
    let upper = fingerprint_code("<?php $obj->PROP;");

    assert_ne!(lower, upper);
}

#[test]
fn test_class_constant_case_sensitive() {
    let lower = fingerprint_code("<?php Foo::const;");
    let upper = fingerprint_code("<?php Foo::CONST;");

    assert_ne!(lower, upper);
}

#[test]
fn test_different_access_types() {
    let prop = fingerprint_code("<?php $obj->prop;");
    let static_prop = fingerprint_code("<?php Foo::$prop;");
    let const_access = fingerprint_code("<?php Foo::CONST;");

    assert_ne!(prop, static_prop);
    assert_ne!(prop, const_access);
    assert_ne!(static_prop, const_access);
}
