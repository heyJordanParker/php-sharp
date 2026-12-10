use indoc::indoc;
use mago_linter::rule::NoIsNullRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = null_comparison,
        rule = NoIsNullRule,
        code = indoc! {r"
            <?php

            if (null === $value) {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = is_null_call,
        rule = NoIsNullRule,
        code = indoc! {r"
            <?php

            if (is_null($value)) {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = is_null_uppercase,
        rule = NoIsNullRule,
        code = indoc! {r"
            <?php

            if (IS_NULL($value)) {
                // ...
            }
        "}
    }

    test_lint_failure! {
        name = is_null_in_expression,
        rule = NoIsNullRule,
        code = indoc! {r"
            <?php

            $result = is_null($foo) ? 'yes' : 'no';
        "}
    }

    test_lint_fix! {
        name = fix_is_null_to_null_comparison,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            if (is_null($value)) {
                // ...
            }
        "#},
        fixed = indoc! {r#"
            <?php

            if (null === $value) {
                // ...
            }
        "#}
    }

    test_lint_fix! {
        name = fix_is_null_to_null_comparison_alias,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            use function is_null as is_that_one_value;

            if (is_that_one_value($value)) {
                // ...
            }
        "#},
        fixed = indoc! {r#"
            <?php

            use function is_null as is_that_one_value;

            if (null === $value) {
                // ...
            }
        "#}
    }

    test_lint_fix! {
        name = fix_negated_is_null_to_strict_not_equal,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            if (!is_null($value)) {
                // ...
            }
        "#},
        fixed = indoc! {r#"
            <?php

            if (null !== $value) {
                // ...
            }
        "#}
    }

    test_lint_fix! {
        name = fix_negated_is_null_with_whitespace,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            echo ! is_null($x);
        "#},
        fixed = indoc! {r#"
            <?php

            echo null !== $x;
        "#}
    }

    test_lint_fix! {
        name = fix_negated_is_null_inside_parens,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            $r = !(is_null($value));
        "#},
        fixed = indoc! {r#"
            <?php

            $r = null !== $value;
        "#}
    }

    test_lint_fix! {
        name = double_negation_strips_to_positive_form,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            $r = !!is_null($value);
        "#},
        fixed = indoc! {r#"
            <?php

            $r = null === $value;
        "#}
    }

    test_lint_fix! {
        name = triple_negation_strips_to_negative_form,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            $r = !!!is_null($value);
        "#},
        fixed = indoc! {r#"
            <?php

            $r = null !== $value;
        "#}
    }

    test_lint_fix! {
        name = redundant_outer_parens_dropped,
        rule = NoIsNullRule,
        code = indoc! {r#"
            <?php

            $r = ((is_null($value)));
        "#},
        fixed = indoc! {r#"
            <?php

            $r = null === $value;
        "#}
    }
