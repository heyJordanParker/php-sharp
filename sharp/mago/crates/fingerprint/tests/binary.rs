use crate::fingerprint::fingerprint_code;

#[test]
fn test_binary_operations_basic() {
    let add1 = fingerprint_code("<?php 1 + 2;");
    let add2 = fingerprint_code("<?php 3 + 4;");
    let sub = fingerprint_code("<?php 1 - 2;");

    assert_ne!(add1, add2);
    assert_ne!(add1, sub);
}

#[test]
fn test_not_equal_equivalence() {
    let ne1 = fingerprint_code("<?php 1 != 2;");
    let ne2 = fingerprint_code("<?php 1 <> 2;");

    assert_eq!(ne1, ne2);
}

#[test]
fn test_keyword_operators_case_insensitive() {
    let inst1 = fingerprint_code("<?php $x instanceof Foo;");
    let inst2 = fingerprint_code("<?php $x INSTANCEOF Foo;");

    assert_eq!(inst1, inst2);
}
