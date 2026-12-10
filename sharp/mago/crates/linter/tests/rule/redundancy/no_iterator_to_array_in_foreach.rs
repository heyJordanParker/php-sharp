use indoc::indoc;
use mago_linter::rule::NoIteratorToArrayInForeachRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = direct_iterator,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            foreach ($iterator as $value) {
                echo $value;
            }
        "}
    }

    test_lint_success! {
        name = iterator_to_array_outside_foreach,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            $items = iterator_to_array($iterator);
        "}
    }

    test_lint_failure! {
        name = iterator_to_array_in_foreach,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            foreach (iterator_to_array($iterator) as $value) {
                echo $value;
            }
        "}
    }

    test_lint_failure! {
        name = iterator_to_array_with_preserve_keys,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            foreach (iterator_to_array($iterator, false) as $value) {
                echo $value;
            }
        "}
    }

    test_lint_failure! {
        name = iterator_to_array_uppercase,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            foreach (ITERATOR_TO_ARRAY($iterator) as $value) {
                echo $value;
            }
        "}
    }

    test_lint_failure! {
        name = iterator_to_array_colon_delimited_with_alias,
        rule = NoIteratorToArrayInForeachRule,
        code = indoc! {r"
            <?php

            use function iterator_to_array as to_Array;

            foreach (to_Array($iterator) as $value):
                echo $value;
            endforeach;
        "}
    }
