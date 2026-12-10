use indoc::indoc;
use mago_linter::rule::NoUnusedClosureCaptureRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = simple_unused_capture,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $base = 10;
            $cb = function () use ($base): int {
                return 0;
            };
        "#}
    }

    test_lint_failure! {
        name = multiple_captures_one_unused,
        rule = NoUnusedClosureCaptureRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $a = 1;
            $b = 2;
            $cb = function () use ($a, $b): int {
                return $a;
            };
        "#}
    }

    test_lint_success! {
        name = capture_used_for_read,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $base = 10;
            $cb = function (int $x) use ($base): int {
                return $x + $base;
            };
        "#}
    }

    test_lint_success! {
        name = capture_used_inside_arrow_function,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $base = 10;
            $cb = function () use ($base): Closure {
                return fn(int $x) => $x + $base;
            };
        "#}
    }

    test_lint_success! {
        name = capture_used_inside_inner_closure_use_clause,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $base = 10;
            $cb = function () use ($base): Closure {
                return function () use ($base): int {
                    return $base;
                };
            };
        "#}
    }

    test_lint_success! {
        name = by_reference_capture_ignored_even_if_unused_in_body,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $sink = null;
            $cb = function () use (&$sink): void {
            };
        "#}
    }

    test_lint_success! {
        name = underscore_capture_silenced,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $_unused = 1;
            $cb = function () use ($_unused): int {
                return 0;
            };
        "#}
    }

    test_lint_success! {
        name = capture_used_via_compact,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $name = 'mago';
            $cb = function () use ($name): array {
                return compact('name');
            };
        "#}
    }

    test_lint_success! {
        name = extract_bails,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $config = ['foo' => 1];
            $cb = function (array $data) use ($config): void {
                extract($data);
            };
        "#}
    }

    test_lint_success! {
        name = variable_variable_bails,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $secret = 'shh';
            $cb = function (string $name) use ($secret): void {
                $$name = 1;
            };
        "#}
    }

    test_lint_success! {
        name = capture_written_only_still_used,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $config = [];
            $cb = function () use ($config): void {
                $config = ['reset'];
            };
        "#}
    }

    test_lint_success! {
        name = closure_without_use_clause_ignored,
        rule = NoUnusedClosureCaptureRule,
        code = indoc! {r#"
            <?php

            $cb = function (int $x): int {
                return $x + 1;
            };
        "#}
    }
