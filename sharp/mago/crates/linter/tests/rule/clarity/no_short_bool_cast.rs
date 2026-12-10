use indoc::indoc;
use mago_linter::rule::NoShortBoolCastRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = bool_cast_is_ok,
        rule = NoShortBoolCastRule,
        code = indoc! {r"
            <?php

            $active = (bool) $value;
        "}
    }

    test_lint_success! {
        name = single_negation_is_ok,
        rule = NoShortBoolCastRule,
        code = indoc! {r"
            <?php

            $inactive = !$active;
        "}
    }

    test_lint_failure! {
        name = double_negation_is_bad,
        rule = NoShortBoolCastRule,
        code = indoc! {r"
            <?php

            $active = !!$value;
        "}
    }
