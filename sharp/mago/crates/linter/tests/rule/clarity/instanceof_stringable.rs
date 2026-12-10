use indoc::indoc;
use mago_linter::rule::InstanceofStringableRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = instanceof_stringable_is_preferred,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            function stringify(mixed $value): string {
                if ($value instanceof Stringable) {
                    return (string) $value;
                }

                return '';
            }
        "}
    }

    test_lint_failure! {
        name = is_object_and_method_exists_detected,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (is_object($x) && method_exists($x, '__toString')) {
                echo (string) $x;
            }
        "}
    }

    test_lint_failure! {
        name = reversed_order_detected,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (method_exists($x, '__toString') && is_object($x)) {
                echo (string) $x;
            }
        "}
    }

    test_lint_failure! {
        name = case_insensitive_method_name_uppercase,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (is_object($x) && method_exists($x, '__TOSTRING')) {
                echo (string) $x;
            }
        "}
    }

    test_lint_failure! {
        name = case_insensitive_method_name_lowercase,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (is_object($x) && method_exists($x, '__tostring')) {
                echo (string) $x;
            }
        "}
    }

    test_lint_success! {
        name = different_method_name_not_flagged,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (is_object($x) && method_exists($x, 'serialize')) {
                echo $x->serialize();
            }
        "}
    }

    test_lint_success! {
        name = different_variables_not_flagged,
        rule = InstanceofStringableRule,
        code = indoc! {r"
            <?php

            if (is_object($x) && method_exists($y, '__toString')) {
                echo (string) $y;
            }
        "}
    }
