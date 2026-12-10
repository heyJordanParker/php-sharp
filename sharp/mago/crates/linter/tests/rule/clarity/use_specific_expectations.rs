use indoc::indoc;
use mago_linter::rule::UseSpecificExpectationsRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    // Success cases
    test_lint_success! {
        name = correct_to_be_true,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->toBeTrue();
            expect($flag)->toBeFalse();
        "#}
    }

    test_lint_success! {
        name = correct_to_be_null,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->toBeNull();
        "#}
    }

    test_lint_success! {
        name = correct_to_be_empty,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($array)->toBeEmpty();
            expect($string)->toBeEmpty();
        "#}
    }

    test_lint_success! {
        name = non_literal_values,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->toBe(42);
            expect($text)->toBe('hello');
            expect($result)->toEqual($expected);
            expect($array)->toBe([1, 2, 3]);
        "#}
    }

    // Failure cases - toBe/toEqual with literals
    test_lint_failure! {
        name = to_be_true_literal,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->toBe(true);
        "#}
    }

    test_lint_failure! {
        name = to_be_false_literal,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($flag)->toBe(false);
        "#}
    }

    test_lint_failure! {
        name = to_equal_true_false,
        rule = UseSpecificExpectationsRule,
        count = 2,
        code = indoc! {r#"
            <?php

            expect($value)->toEqual(true);
            expect($flag)->toEqual(false);
        "#}
    }

    test_lint_failure! {
        name = to_be_null_literal,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->toBe(null);
        "#}
    }

    test_lint_failure! {
        name = to_equal_null,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->toEqual(null);
        "#}
    }

    test_lint_failure! {
        name = to_be_empty_array,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($array)->toBe([]);
        "#}
    }

    test_lint_failure! {
        name = to_be_empty_string,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($string)->toBe('');
        "#}
    }

    test_lint_failure! {
        name = to_equal_empty_array,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($array)->toEqual([]);
        "#}
    }

    // Failure cases - double negatives
    test_lint_failure! {
        name = not_to_be_false,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeFalse();
        "#}
    }

    test_lint_failure! {
        name = not_to_be_true,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeTrue();
        "#}
    }

    // Case insensitivity tests
    test_lint_failure! {
        name = case_insensitive_to_be,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->TOBE(true);
        "#}
    }

    test_lint_failure! {
        name = case_insensitive_to_equal,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->ToEqual(null);
        "#}
    }

    test_lint_failure! {
        name = case_insensitive_not_to_be_false,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->not->TOBEFALSE();
        "#}
    }

    // Multiple violations
    test_lint_failure! {
        name = multiple_violations,
        rule = UseSpecificExpectationsRule,
        count = 6,
        code = indoc! {r#"
            <?php

            expect($a)->toBe(true);
            expect($b)->toBe(false);
            expect($c)->toBe(null);
            expect($d)->toBe([]);
            expect($e)->not->toBeFalse();
            expect($f)->not->toBeTrue();
        "#}
    }

    test_lint_success! {
        name = and_resets_not_context,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeNull()->and($other)->toBeTrue();
        "#}
    }

    test_lint_success! {
        name = and_resets_not_context_to_be_false,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeNull()->and($other)->toBeFalse();
        "#}
    }

    test_lint_success! {
        name = and_resets_not_context_multiple_and,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($a)->not->toBeNull()->and($b)->toBeTrue()->and($c)->toBeFalse();
        "#}
    }

    test_lint_success! {
        name = and_with_not_after_and,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($a)->not->toBeNull()->and($b)->not->toBeNull();
        "#}
    }

    test_lint_success! {
        name = chained_without_not,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($a)->toBeTrue()->and($b)->toBeFalse()->and($c)->toBeNull();
        "#}
    }

    test_lint_success! {
        name = and_resets_not_context_to_be_empty,
        rule = UseSpecificExpectationsRule,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeEmpty()->and($other)->toBeEmpty();
        "#}
    }

    test_lint_failure! {
        name = not_to_be_true_before_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeTrue()->and($other)->toBeNull();
        "#}
    }

    test_lint_failure! {
        name = not_to_be_false_before_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($value)->not->toBeFalse()->and($other)->toBeNull();
        "#}
    }

    test_lint_failure! {
        name = not_after_and_is_still_flagged,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a)->toBeNull()->and($b)->not->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = violations_on_both_sides_of_and,
        rule = UseSpecificExpectationsRule,
        count = 2,
        code = indoc! {r#"
            <?php

            expect($a)->not->toBeTrue()->and($b)->not->toBeFalse();
        "#}
    }

    test_lint_failure! {
        name = to_be_literal_after_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a)->toBeNull()->and($b)->toBe(true);
        "#}
    }

    test_lint_failure! {
        name = to_equal_null_after_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a)->toBeTrue()->and($b)->toEqual(null);
        "#}
    }

    test_lint_failure! {
        name = to_be_empty_array_after_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a)->toBeTrue()->and($b)->toBe([]);
        "#}
    }

    test_lint_failure! {
        name = to_be_empty_string_after_and,
        rule = UseSpecificExpectationsRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect($a)->toBeTrue()->and($b)->toBe('');
        "#}
    }
