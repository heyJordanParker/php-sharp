use indoc::indoc;
use mago_linter::rule::SwitchContinueToBreakRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = break_in_switch_is_ok,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    echo 'one';
                    break;
                default:
                    echo 'other';
                    break;
            }
        "}
    }

    test_lint_failure! {
        name = continue_in_switch_is_bad,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    echo 'one';
                    continue;
            }
        "}
    }

    test_lint_failure! {
        name = continue_1_in_switch_is_bad,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    echo 'one';
                    continue 1;
            }
        "}
    }

    test_lint_success! {
        name = continue_2_in_switch_is_ok,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            foreach ($items as $item) {
                switch ($item) {
                    case 1:
                        continue 2;
                }
            }
        "}
    }

    test_lint_failure! {
        name = nested_continue_in_switch_is_bad,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    if ($cond) {
                        continue;
                    }
                    break;
            }
        "}
    }

    test_lint_success! {
        name = continue_inside_nested_loop_is_ok,
        rule = SwitchContinueToBreakRule,
        code = indoc! {r"
            <?php

            switch ($value) {
                case 1:
                    while ($cond) {
                        continue;
                    }
                    break;
            }
        "}
    }
