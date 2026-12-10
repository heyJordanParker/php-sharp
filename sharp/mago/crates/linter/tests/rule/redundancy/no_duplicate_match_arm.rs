use indoc::indoc;
use mago_linter::rule::NoDuplicateMatchArmRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = duplicate_literal_results_are_reported,
        rule = NoDuplicateMatchArmRule,
        count = 2,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => 'high',
                2 => 'high', // duplicate of arm 1
                3 => 'high', // duplicate of arm 1
            };
        "#},
    }

    test_lint_failure! {
        name = computed_results_are_compared_by_value,
        rule = NoDuplicateMatchArmRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => 1 + 2,  // 3
                2 => -(-3),  // 3 - duplicate of arm 1
            };
        "#},
    }

    test_lint_failure! {
        name = boolean_negation_is_folded,
        rule = NoDuplicateMatchArmRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => !23,   // false
                2 => false, // false - duplicate of arm 1
            };
        "#},
    }

    test_lint_failure! {
        name = bitwise_and_comparison_are_folded,
        rule = NoDuplicateMatchArmRule,
        count = 3,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => 1 << 2,    // 4
                2 => 2 ** 2,    // 4    - duplicate of arm 1
                3 => 2 + 2,     // 4    - duplicate of arm 1
                4 => 2 > 1,     // true
                5 => true,      // true - duplicate of arm 4
            };
        "#},
    }

    test_lint_success! {
        name = division_by_zero_is_not_folded,
        rule = NoDuplicateMatchArmRule,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => 1 / 0,
                2 => 1 / 0,
            };
        "#},
    }

    test_lint_success! {
        name = distinct_results_are_allowed,
        rule = NoDuplicateMatchArmRule,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => 'low',
                2, 3 => 'high',
            };
        "#},
    }

    test_lint_success! {
        name = non_constant_results_are_ignored,
        rule = NoDuplicateMatchArmRule,
        code = indoc! {r#"
            <?php

            $result = match ($value) {
                1 => foo(),
                2 => foo(),
            };
        "#},
    }
