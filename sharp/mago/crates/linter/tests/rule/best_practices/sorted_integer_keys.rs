use indoc::indoc;
use mago_linter::rule::SortedIntegerKeysRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = already_sorted,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [0 => 'a', 1 => 'b', 2 => 'c'];
        "}
    }

    test_lint_success! {
        name = string_keys,
        rule = SortedIntegerKeysRule,
        code = indoc! {r#"
            <?php

            $config = ['host' => 'localhost', 'port' => 3306];
        "#}
    }

    test_lint_success! {
        name = no_keys,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = ['a', 'b', 'c'];
        "}
    }

    test_lint_success! {
        name = single_element,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [1 => 'a'];
        "}
    }

    test_lint_success! {
        name = empty_array,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [];
        "}
    }

    test_lint_success! {
        name = mixed_keys,
        rule = SortedIntegerKeysRule,
        code = indoc! {r#"
            <?php

            $items = [0 => 'a', 'key' => 'b', 1 => 'c'];
        "#}
    }

    test_lint_success! {
        name = equal_keys_is_ok,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [1 => 'a', 1 => 'b', 2 => 'c'];
        "}
    }

    test_lint_failure! {
        name = unsorted_keys,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $weights = [
                3  => 0.506,
                5  => 0.21246,
                10 => 0.10823,
                20 => 0.06206,
                2  => 0.06011,
                4  => 0.01233,
            ];
        "}
    }

    test_lint_failure! {
        name = unsorted_legacy_array,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = array(3 => 'c', 1 => 'a', 2 => 'b');
        "}
    }

    test_lint_failure! {
        name = reversed_keys,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [2 => 'b', 1 => 'a', 0 => 'c'];
        "}
    }

    test_lint_success! {
        name = variadic_element_skips,
        rule = SortedIntegerKeysRule,
        code = indoc! {r"
            <?php

            $items = [3 => 'c', ...$other, 1 => 'a'];
        "}
    }
