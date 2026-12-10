use indoc::indoc;
use mago_linter::rule::ExcessiveNestingRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = shallow_nesting,
        rule = ExcessiveNestingRule,
        code = indoc! {r#"
            <?php

            if ($a) {
                if ($b) {
                    echo "ok";
                }
            }
        "#}
    }

    test_lint_failure! {
        name = exceeds_default_threshold,
        rule = ExcessiveNestingRule,
        code = indoc! {r#"
            <?php

            if ($a) { if ($b) { if ($c) { if ($d) { if ($e) { if ($f) { if ($g) { if ($h) {
                echo "deep";
            } } } } } } } }
        "#}
    }

    test_lint_success! {
        name = within_custom_threshold,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| s.rules.excessive_nesting.config.threshold = 3,
        code = indoc! {r#"
            <?php

            if ($a) { if ($b) { if ($c) {
                echo "ok";
            } } }
        "#}
    }

    test_lint_failure! {
        name = exceeds_custom_threshold,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| s.rules.excessive_nesting.config.threshold = 2,
        code = indoc! {r#"
            <?php

            if ($a) { if ($b) { if ($c) {
                echo "deep";
            } } }
        "#}
    }

    test_lint_failure! {
        name = method_exceeds_function_like_threshold,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_nesting.config.threshold = 100;
            s.rules.excessive_nesting.config.function_like_threshold = Some(2);
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { if ($b) { if ($c) {
                        echo "deep in method";
                    } } }
                }
            }
        "#}
    }

    test_lint_success! {
        name = method_within_function_like_threshold,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_nesting.config.threshold = 100;
            s.rules.excessive_nesting.config.function_like_threshold = Some(5);
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { if ($b) { echo "ok"; } }
                }
            }
        "#}
    }

    test_lint_failure! {
        name = closure_exceeds_function_like_threshold,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| {
            s.rules.excessive_nesting.config.threshold = 100;
            s.rules.excessive_nesting.config.function_like_threshold = Some(1);
        },
        code = indoc! {r#"
            <?php

            $fn = function () {
                if ($a) { if ($b) {
                    echo "deep";
                } }
            };
        "#}
    }

    test_lint_success! {
        name = no_function_like_threshold_preserves_bc,
        rule = ExcessiveNestingRule,
        settings = |s: &mut Settings| s.rules.excessive_nesting.config.threshold = 5,
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                    if ($a) { if ($b) { echo "ok"; } }
                }
            }
        "#}
    }
