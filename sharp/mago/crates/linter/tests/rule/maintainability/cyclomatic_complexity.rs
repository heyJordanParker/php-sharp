use indoc::indoc;
use mago_linter::rule::CyclomaticComplexityRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = simple_class,
        rule = CyclomaticComplexityRule,
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { echo "ok"; }
                }
            }
        "#}
    }

    test_lint_failure! {
        name = complex_class_exceeds_threshold,
        rule = CyclomaticComplexityRule,
        settings = |s: &mut Settings| s.rules.cyclomatic_complexity.config.threshold = 2,
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { echo "1"; }
                    if ($b) { echo "2"; }
                    if ($c) { echo "3"; }
                }
            }
        "#}
    }

    test_lint_success! {
        name = simple_function,
        rule = CyclomaticComplexityRule,
        code = indoc! {r#"
            <?php

            function foo(): void {
                if ($a) { echo "ok"; }
            }
        "#}
    }

    test_lint_failure! {
        name = complex_function_exceeds_threshold,
        rule = CyclomaticComplexityRule,
        settings = |s: &mut Settings| s.rules.cyclomatic_complexity.config.threshold = 1,
        code = indoc! {r#"
            <?php

            function foo(): void {
                if ($a) { echo "1"; }
                if ($b) { echo "2"; }
            }
        "#}
    }

    test_lint_failure! {
        name = method_exceeds_method_threshold,
        rule = CyclomaticComplexityRule,
        settings = |s: &mut Settings| {
            s.rules.cyclomatic_complexity.config.threshold = 100;
            s.rules.cyclomatic_complexity.config.method_threshold = Some(2);
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function complex(): void {
                    if ($a) { echo "1"; }
                    if ($b) { echo "2"; }
                    if ($c) { echo "3"; }
                }
            }
        "#}
    }

    test_lint_failure! {
        name = a_sharp_for_of_loop_is_a_decision,
        rule = CyclomaticComplexityRule,
        filename = "Cart.sharp",
        settings = |s: &mut Settings| {
            s.rules.cyclomatic_complexity.config.threshold = 100;
            s.rules.cyclomatic_complexity.config.method_threshold = Some(1);
        },
        code = indoc! {r#"
            namespace Shop;

            public class Cart
            {
                public void tally(List<int> items)
                {
                    for (const item of items) {
                    }
                }
            }
        "#}
    }

    test_lint_success! {
        name = method_within_method_threshold,
        rule = CyclomaticComplexityRule,
        settings = |s: &mut Settings| {
            s.rules.cyclomatic_complexity.config.threshold = 100;
            s.rules.cyclomatic_complexity.config.method_threshold = Some(10);
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function simple(): void {
                    if ($a) { echo "ok"; }
                }
            }
        "#}
    }

    test_lint_success! {
        name = no_method_threshold_preserves_bc,
        rule = CyclomaticComplexityRule,
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { echo "1"; }
                    if ($b) { echo "2"; }
                }
            }
        "#}
    }

    test_lint_failure! {
        name = both_class_and_method_thresholds,
        rule = CyclomaticComplexityRule,
        count = 2,
        settings = |s: &mut Settings| {
            s.rules.cyclomatic_complexity.config.threshold = 3;
            s.rules.cyclomatic_complexity.config.method_threshold = Some(2);
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function a(): void {
                    if ($x) { echo "1"; }
                    if ($y) { echo "2"; }
                    if ($z) { echo "3"; }
                }
                public function b(): void {
                    if ($w) { echo "4"; }
                }
            }
        "#}
    }
