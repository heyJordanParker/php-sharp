use crate::fingerprint::fingerprint_code;

#[test]
fn test_parentheses_do_not_affect_fingerprint() {
    let expr1 = fingerprint_code("<?php 1 + 2;");
    let expr2 = fingerprint_code("<?php (1 + 2);");
    let expr3 = fingerprint_code("<?php ((1 + 2));");

    assert_eq!(expr1, expr2);
    assert_eq!(expr1, expr3);
}

#[test]
fn test_expression_delegation() {
    let lit = fingerprint_code("<?php 42;");
    let var = fingerprint_code("<?php $x;");
    let bin = fingerprint_code("<?php 1 + 2;");

    assert_ne!(lit, var);
    assert_ne!(lit, bin);
    assert_ne!(var, bin);
}
