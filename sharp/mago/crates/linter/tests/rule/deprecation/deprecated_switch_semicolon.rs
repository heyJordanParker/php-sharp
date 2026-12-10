use indoc::indoc;
use mago_linter::rule::DeprecatedSwitchSemicolonRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = deprecated_switch_semicolon,
        rule = DeprecatedSwitchSemicolonRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1;
                    // code for case 1
                    break;
                case 2;
                    // code for case 2
                    break;
                default;
                    // default case
                    break;
            }
        "}
    }

    test_lint_success! {
        name = switch_colon_not_flagged,
        rule = DeprecatedSwitchSemicolonRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    // code for case 1
                    break;
                case 2:
                    // code for case 2
                    break;
                default:
                    // default case
                    break;
            }
        "}
    }
