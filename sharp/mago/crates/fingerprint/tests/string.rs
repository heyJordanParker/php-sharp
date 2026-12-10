use crate::fingerprint::fingerprint_code;

#[test]
fn test_string_types_unique() {
    let shell = fingerprint_code("<?php `echo hello`;");
    let interpolated = fingerprint_code("<?php \"hello\";");
    let heredoc = fingerprint_code("<?php <<<EOT\nhello\nEOT;\n");
    let nowdoc = fingerprint_code("<?php <<<'EOT'\nhello\nEOT;\n");

    assert_ne!(shell, interpolated);
    assert_ne!(interpolated, heredoc);
    assert_ne!(heredoc, nowdoc);
}

#[test]
fn test_string_interpolation() {
    let simple = fingerprint_code("<?php \"hello\";");
    let with_var = fingerprint_code("<?php \"hello $name\";");
    let with_braced = fingerprint_code("<?php \"hello {$name}\";");

    assert_ne!(simple, with_var);
    assert_ne!(simple, with_braced);
    assert_ne!(with_var, with_braced);
}
