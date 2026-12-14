use indoc::indoc;
use mago_linter::rule::LowercaseKeywordRule;

use crate::harness::test_lint_failure;

test_lint_failure! {
    name = uppercase_keywords_and_constants_flagged,
    rule = LowercaseKeywordRule,
    count = 5,
    code = indoc! {r#"
            <?php

            IF (TRUE) {
                $x = NULL;
            } ELSE {
                $x = FALSE;
            }
        "#}
}
