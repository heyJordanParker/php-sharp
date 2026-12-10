use indoc::indoc;
use mago_linter::rule::NoIssetRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = null_comparison_is_allowed,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            if ($value !== null) {
                echo $value;
            }
        "}
    }

    test_lint_success! {
        name = null_coalescing_is_allowed,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            $result = $value ?? 'default';
        "}
    }

    test_lint_success! {
        name = array_key_exists_is_allowed,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            if (array_key_exists('key', $array)) {
                echo $array['key'];
            }
        "}
    }

    test_lint_failure! {
        name = simple_isset_fails,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            if (isset($value)) {
                echo $value;
            }
        "}
    }

    test_lint_failure! {
        name = isset_with_array_key_fails,
        rule = NoIssetRule,
        code = indoc! {r#"
            <?php

            if (isset($array['key'])) {
                echo $array['key'];
            }
        "#}
    }

    test_lint_failure! {
        name = isset_with_multiple_args_fails,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            if (isset($a, $b, $c)) {
                echo 'all set';
            }
        "}
    }

    test_lint_failure! {
        name = negated_isset_fails,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            if (!isset($value)) {
                $value = 'default';
            }
        "}
    }

    test_lint_failure! {
        name = isset_in_ternary_fails,
        rule = NoIssetRule,
        code = indoc! {r"
            <?php

            $result = isset($value) ? $value : 'default';
        "}
    }
