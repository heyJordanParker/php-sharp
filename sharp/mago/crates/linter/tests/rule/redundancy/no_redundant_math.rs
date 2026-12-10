use crate::harness::collect_issues;
use indoc::indoc;
use mago_linter::rule::NoRedundantMathRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = float_division_is_not_redundant,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            function fraction(int $x): float {
                return (4 / 3) * $x;
            }
        "}
    }

    test_lint_success! {
        name = complex_float_division,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            $val = 10 / 4; // 2.5
            $val2 = 5 / 2; // 2.5
        "}
    }

    test_lint_success! {
        name = valid_arithmetic,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            $a = $x * 2;
            $b = $x + 1;
            $c = $x - 5;
            $d = $x / 2;
        "}
    }

    test_lint_failure! {
        name = redundant_division_by_one,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            $a = $x / 1;
        "}
    }

    test_lint_failure! {
        name = redundant_multiplication_by_one,
        rule = NoRedundantMathRule,
        count = 2,
        code = indoc! {r"
            <?php

            $a = $x * 1;
            $b = 1 * $x;
        "}
    }

    test_lint_failure! {
        name = redundant_addition_of_zero,
        rule = NoRedundantMathRule,
        count = 2,
        code = indoc! {r"
            <?php

            $a = $x + 0;
            $b = 0 + $x;
        "}
    }

    test_lint_failure! {
        name = redundant_subtraction_of_zero,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            $a = $x - 0;
        "}
    }

    #[test]
    fn subtraction_from_zero_suggests_negation() {
        let issues = collect_issues::<NoRedundantMathRule, fn(&mut Settings)>(
            indoc! {r#"
                <?php

                declare(strict_types=1);

                namespace Foo;

                function baz(): string
                {
                    $string = \uniqid('some-unique-string-');

                    return \mb_substr($string, 0 - \mb_strlen("foo"));
                }
            "#},
            None,
            None,
        );

        assert_eq!(issues.len(), 1);

        let Some(issue) = issues.iter().next() else {
            panic!("expected a no-redundant-math issue");
        };

        assert_eq!(issue.message, "Redundant subtraction from `0`: subtracting from 0 is equivalent to negation.");
        assert_eq!(
            issue.annotations.first().and_then(|annotation| annotation.message.as_deref()),
            Some("`0 - $x` is equivalent to `-$x`")
        );
        assert_eq!(issue.help.as_deref(), Some("Replace `0 - $x` with unary negation."));
    }

    test_lint_failure! {
        name = redundant_modulo_one,
        rule = NoRedundantMathRule,
        code = indoc! {r"
            <?php

            $a = $x % 1;
        "}
    }

    test_lint_failure! {
        name = redundant_negation_operations,
        rule = NoRedundantMathRule,
        count = 3,
        code = indoc! {r"
            <?php

            $a = $x * -1;
            $b = $x / -1;
            $c = $x % -1;
        "}
    }
