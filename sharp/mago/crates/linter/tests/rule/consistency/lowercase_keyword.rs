use indoc::indoc;
use mago_linter::integration::Integration;
use mago_linter::rule::LowercaseKeywordRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    fn drupal(s: &mut Settings) {
        s.integrations.insert(Integration::Drupal);
    }

    test_lint_success! {
        name = drupal_uppercase_constants_allowed,
        rule = LowercaseKeywordRule,
        settings = drupal,
        code = indoc! {r#"
            <?php

            $a = NULL;
            $b = TRUE;
            $c = FALSE;
        "#}
    }

    test_lint_failure! {
        name = drupal_other_keywords_still_flagged,
        rule = LowercaseKeywordRule,
        count = 2,
        settings = drupal,
        code = indoc! {r#"
            <?php

            IF (TRUE) {
                $x = NULL;
            } ELSE {
                $x = FALSE;
            }
        "#}
    }

    test_lint_failure! {
        name = uppercase_constants_flagged_without_drupal,
        rule = LowercaseKeywordRule,
        count = 3,
        code = indoc! {r#"
            <?php

            $a = NULL;
            $b = TRUE;
            $c = FALSE;
        "#}
    }
