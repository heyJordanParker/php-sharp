use indoc::indoc;
use mago_linter::rule::StrContainsRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = str_contains_is_preferred,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            $haystack = 'hello world';
            $needle = 'world';

            if (str_contains($haystack, $needle)) {
                echo 'Found';
            }

            if (!str_contains($haystack, 'foo')) {
                echo 'Not found';
            }
        "}
    }

    test_lint_failure! {
        name = strpos_not_identical_false_should_use_str_contains,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (strpos('hello', 'world') !== false) {
                echo 'Found';
            }
        "}
    }

    test_lint_failure! {
        name = strpos_identical_false_should_use_negated_str_contains,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (strpos('hello', 'world') === false) {
                echo 'Not found';
            }
        "}
    }

    test_lint_failure! {
        name = strpos_loose_equal_false_warns_about_unsafe_comparison,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (strpos('hello', 'world') == false) {
                echo 'Not found';
            }
        "}
    }

    test_lint_failure! {
        name = strpos_not_equal_false_warns_about_unsafe_comparison,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (strpos('hello', 'world') != false) {
                echo 'Found';
            }
        "}
    }

    test_lint_failure! {
        name = strpos_angled_not_equal_false_warns_about_unsafe_comparison,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (strpos('hello', 'world') <> false) {
                echo 'Found';
            }
        "}
    }

    test_lint_failure! {
        name = false_on_left_side_also_detected,
        rule = StrContainsRule,
        code = indoc! {r"
            <?php

            if (false !== strpos('hello', 'world')) {
                echo 'Found';
            }
        "}
    }

    test_lint_failure! {
        name = multiple_strpos_comparisons_strict_and_loose,
        rule = StrContainsRule,
        count = 4,
        code = indoc! {r"
            <?php

            // Strict - can be safely replaced
            if (strpos($a, $b) !== false) {
                echo 'Found';
            }

            // Strict - can be safely replaced
            if (strpos($c, $d) === false) {
                echo 'Not found';
            }

            // Loose - unsafe, only warning
            if (strpos($e, $f) == false) {
                echo 'Maybe not found';
            }

            // Loose - unsafe, only warning
            if (strpos($g, $h) != false) {
                echo 'Maybe found';
            }
        "}
    }
