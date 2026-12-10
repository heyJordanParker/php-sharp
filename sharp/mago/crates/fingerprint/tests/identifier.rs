use crate::fingerprint::fingerprint_code;

#[test]
fn test_identifier_case_insensitive_without_resolution() {
    let fp1 = fingerprint_code("<?php class Foo {}");
    let fp2 = fingerprint_code("<?php class FOO {}");
    let fp3 = fingerprint_code("<?php class foo {}");

    assert_eq!(fp1, fp2);
    assert_eq!(fp1, fp3);
}

#[test]
fn test_different_identifiers() {
    let foo_fp = fingerprint_code("<?php class Foo {}");
    let bar_fp = fingerprint_code("<?php class Bar {}");

    assert_ne!(foo_fp, bar_fp);
}

#[test]
fn test_function_names_case_insensitive() {
    let fp1 = fingerprint_code("<?php function myFunc() {}");
    let fp2 = fingerprint_code("<?php function MyFunc() {}");
    let fp3 = fingerprint_code("<?php function MYFUNC() {}");

    assert_eq!(fp1, fp2);
    assert_eq!(fp1, fp3);
}
