use indoc::indoc;
use mago_linter::rule::PreferPreIncrementRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = pre_increment_is_ok,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            ++$i;
            --$count;
        "}
    }

    test_lint_failure! {
        name = post_increment_is_bad,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            $i++;
        "}
    }

    test_lint_failure! {
        name = post_decrement_is_bad,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            $count--;
        "}
    }

    test_lint_failure! {
        name = post_increment_in_for_loop_is_bad,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            for ($i = 0; $i < $count; $i++) {
            }
        "}
    }

    test_lint_success! {
        name = post_increment_in_assignment_is_ok,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            $a = $b++;
        "}
    }

    test_lint_success! {
        name = post_increment_in_function_arg_is_ok,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            foo($b++);
        "}
    }

    test_lint_success! {
        name = post_increment_in_array_index_is_ok,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            $a[$b++];
        "}
    }

    test_lint_success! {
        name = post_increment_in_return_is_ok,
        rule = PreferPreIncrementRule,
        code = indoc! {r"
            <?php

            function foo() {
                return $i++;
            }
        "}
    }
