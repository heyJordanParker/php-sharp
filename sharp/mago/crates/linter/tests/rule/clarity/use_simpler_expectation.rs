use indoc::indoc;
use mago_linter::rule::UseSimplerExpectationRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    // Success cases
    test_lint_success! {
        name = direct_expectations,
        rule = UseSimplerExpectationRule,
        code = indoc! {r#"
            <?php

            expect($condition)->toBeTrue();
            expect($condition)->toBeFalse();
        "#}
    }

    test_lint_success! {
        name = dedicated_matchers,
        rule = UseSimplerExpectationRule,
        code = indoc! {r#"
            <?php

            expect($a)->toBeGreaterThan($b);
            expect($a)->toBeGreaterThanOrEqual($b);
            expect($a)->toBeLessThan($b);
            expect($a)->toBeLessThanOrEqual($b);
            expect($a)->toBe($b);
            expect($a)->not->toBe($b);
            expect($obj)->toBeInstanceOf(ClassName::class);
            expect($value)->toBeBetween(1, 10);
        "#}
    }

    test_lint_success! {
        name = non_pattern_expressions,
        rule = UseSimplerExpectationRule,
        code = indoc! {r#"
            <?php

            expect($a && $b)->toBeTrue();
            expect($a || $b)->toBeFalse();
            expect($a == $b)->toBeTrue();
            expect($a != $b)->toBeTrue();
        "#}
    }

    // Negation patterns
    test_lint_failure! {
        name = negated_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(!$condition)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = negated_to_be_false,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(!$condition)->toBeFalse();
        "#}
    }

    // Comparison patterns
    test_lint_failure! {
        name = greater_than_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a > $b)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = greater_than_or_equal_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a >= $b)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = less_than_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a < $b)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = less_than_or_equal_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a <= $b)->toBeTrue();
        "#}
    }

    // Equality patterns
    test_lint_failure! {
        name = identical_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a === $b)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = not_identical_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a !== $b)->toBeTrue();
        "#}
    }

    // Instanceof pattern
    test_lint_failure! {
        name = instanceof_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($obj instanceof ClassName)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = instanceof_fqn_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($obj instanceof \Namespace\ClassName)->toBeTrue();
        "#}
    }

    // Between pattern
    test_lint_failure! {
        name = range_check_gte_lte,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($x >= 1 && $x <= 10)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = range_check_gt_lt,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($x > 0 && $x < 100)->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = range_check_reversed_order,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($x <= 10 && $x >= 1)->toBeTrue();
        "#}
    }

    // Case insensitivity
    test_lint_failure! {
        name = case_insensitive_to_be_true,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(!$condition)->TOBETRUE();
        "#}
    }

    test_lint_failure! {
        name = case_insensitive_to_be_false,
        rule = UseSimplerExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(!$condition)->ToBeFalse();
        "#}
    }

    // Multiple violations
    test_lint_failure! {
        name = multiple_violations,
        rule = UseSimplerExpectationRule,
        count = 5,
        code = indoc! {r#"
            <?php

            expect(!$a)->toBeTrue();
            expect($a > $b)->toBeTrue();
            expect($a === $b)->toBeTrue();
            expect($obj instanceof Foo)->toBeTrue();
            expect($x >= 1 && $x <= 10)->toBeTrue();
        "#}
    }
