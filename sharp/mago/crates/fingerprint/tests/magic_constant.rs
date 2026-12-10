use crate::fingerprint::fingerprint_code;

#[test]
fn test_magic_constants_by_variant() {
    let line1 = fingerprint_code("<?php __LINE__;");
    let line2 = fingerprint_code("<?php __LINE__;");
    let file = fingerprint_code("<?php __FILE__;");

    assert_eq!(line1, line2);

    assert_ne!(line1, file);
}

#[test]
fn test_all_magic_constant_variants_unique() {
    let fingerprints = [
        fingerprint_code("<?php __LINE__;"),
        fingerprint_code("<?php __FILE__;"),
        fingerprint_code("<?php __DIR__;"),
        fingerprint_code("<?php __TRAIT__;"),
        fingerprint_code("<?php __METHOD__;"),
        fingerprint_code("<?php __FUNCTION__;"),
        fingerprint_code("<?php __NAMESPACE__;"),
        fingerprint_code("<?php __CLASS__;"),
    ];

    for i in 0..fingerprints.len() {
        for j in (i + 1)..fingerprints.len() {
            assert_ne!(
                fingerprints[i], fingerprints[j],
                "Magic constants at index {i} and {j} have the same fingerprint"
            );
        }
    }
}
