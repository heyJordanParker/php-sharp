use indoc::indoc;
use mago_linter::rule::NoNegatedTernaryRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = simple_negated_ternary,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = !$foo ? 1 : 0;
        "#}
    }

    test_lint_failure! {
        name = double_negation_still_fires,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = !!$foo ? 1 : 0;
        "#}
    }

    test_lint_failure! {
        name = negated_method_call,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = !$obj->isReady() ? 'wait' : 'go';
        "#}
    }

    test_lint_failure! {
        name = not_identical_condition,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo !== null ? transform($foo) : null;
        "#}
    }

    test_lint_failure! {
        name = not_equal_condition,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo != 0 ? 'nonzero' : 'zero';
        "#}
    }

    test_lint_failure! {
        name = angled_not_equal_condition,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo <> 0 ? 'nonzero' : 'zero';
        "#}
    }

    test_lint_success! {
        name = positive_condition_is_kept,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo ? 0 : 1;
        "#}
    }

    test_lint_success! {
        name = shorthand_ternary_with_negation_is_ignored,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = !$foo ?: 0;
        "#}
    }

    test_lint_success! {
        name = comparison_condition_is_kept,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo === null ? 'a' : 'b';
        "#}
    }

    test_lint_success! {
        name = bitwise_not_condition_is_ignored,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = ~$foo ? 1 : 0;
        "#}
    }

    test_lint_success! {
        name = positive_identity_condition_is_kept,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo === null ? 'null' : 'value';
        "#}
    }

    test_lint_success! {
        name = relational_condition_is_kept,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo < 0 ? 'negative' : 'positive';
        "#}
    }

    test_lint_success! {
        name = not_equal_in_shorthand_ternary_is_ignored,
        rule = NoNegatedTernaryRule,
        code = indoc! {r#"
            <?php

            $x = $foo !== null ?: 'fallback';
        "#}
    }
