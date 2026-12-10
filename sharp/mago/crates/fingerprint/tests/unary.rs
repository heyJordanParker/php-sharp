use crate::fingerprint::fingerprint_code;

#[test]
fn test_unary_prefix_operations() {
    let not = fingerprint_code("<?php !true;");
    let neg = fingerprint_code("<?php -5;");
    let plus = fingerprint_code("<?php +5;");

    assert_ne!(not, neg);
    assert_ne!(neg, plus);
}

#[test]
fn test_cast_normalization() {
    let bool1 = fingerprint_code("<?php (bool)$x;");
    let bool2 = fingerprint_code("<?php (boolean)$x;");
    assert_eq!(bool1, bool2, "bool and boolean casts should be equivalent");

    let int1 = fingerprint_code("<?php (int)$x;");
    let int2 = fingerprint_code("<?php (integer)$x;");
    assert_eq!(int1, int2, "int and integer casts should be equivalent");

    let float1 = fingerprint_code("<?php (float)$x;");
    let float2 = fingerprint_code("<?php (double)$x;");
    let float3 = fingerprint_code("<?php (real)$x;");
    assert_eq!(float1, float2, "float and double casts should be equivalent");
    assert_eq!(float1, float3, "float and real casts should be equivalent");
}

#[test]
fn test_unary_postfix_operations() {
    let inc = fingerprint_code("<?php $x++;");
    let dec = fingerprint_code("<?php $x--;");

    assert_ne!(inc, dec);
}
