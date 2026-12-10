use crate::fingerprint::fingerprint_code;

#[test]
fn test_direct_variables() {
    let var1 = fingerprint_code("<?php $foo;");
    let var2 = fingerprint_code("<?php $bar;");
    let var3 = fingerprint_code("<?php $foo;");

    assert_eq!(var1, var3);
    assert_ne!(var1, var2);
}

#[test]
fn test_variable_names_are_case_sensitive() {
    let var1 = fingerprint_code("<?php $foo;");
    let var2 = fingerprint_code("<?php $Foo;");
    let var3 = fingerprint_code("<?php $FOO;");

    assert_ne!(var1, var2);
    assert_ne!(var1, var3);
    assert_ne!(var2, var3);
}

#[test]
fn test_nested_variables() {
    let var1 = fingerprint_code("<?php $$foo;");
    let var2 = fingerprint_code("<?php $foo;");

    assert_ne!(var1, var2);
}
