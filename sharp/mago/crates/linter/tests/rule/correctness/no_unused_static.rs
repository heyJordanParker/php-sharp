use indoc::indoc;
use mago_linter::rule::NoUnusedStaticRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = simple_unused_static,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                static $forgotten;
            }
        "#}
    }

    test_lint_failure! {
        name = unused_static_with_initializer,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                static $counter = 0;
            }
        "#}
    }

    test_lint_failure! {
        name = multiple_in_one_static_some_unused,
        rule = NoUnusedStaticRule,
        count = 1,
        code = indoc! {r#"
            <?php

            function f(): int {
                static $used = 0, $unused = 0;
                return ++$used;
            }
        "#}
    }

    test_lint_failure! {
        name = static_unused_in_closure,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            $cb = function (): void {
                static $forgotten = 0;
            };
        "#}
    }

    test_lint_failure! {
        name = static_unused_in_method,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            class C {
                public function tick(): void {
                    static $never_touched = 0;
                }
            }
        "#}
    }

    test_lint_success! {
        name = static_used_via_increment,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function next_id(): int {
                static $counter = 0;
                return ++$counter;
            }
        "#}
    }

    test_lint_success! {
        name = static_used_in_compact,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function snapshot(): array {
                static $latest = null;
                return compact('latest');
            }
        "#}
    }

    test_lint_success! {
        name = static_used_inside_nested_closure_use_clause,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function next(): Closure {
                static $counter = 0;
                return function () use ($counter): int {
                    return $counter;
                };
            }
        "#}
    }

    test_lint_success! {
        name = static_used_inside_arrow_function,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function next(): Closure {
                static $counter = 0;
                return fn() => $counter;
            }
        "#}
    }

    test_lint_success! {
        name = static_underscore_silenced,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                static $_unused = 0;
            }
        "#}
    }

    test_lint_success! {
        name = extract_bails,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(array $data): void {
                static $secret = 'shh';
                extract($data);
            }
        "#}
    }

    test_lint_success! {
        name = variable_variable_bails,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                static $secret = 'shh';
                $name = 'thing';
                $$name = 1;
            }
        "#}
    }

    test_lint_success! {
        name = static_written_only_still_used,
        rule = NoUnusedStaticRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                static $log = [];
                $log[] = 'event';
            }
        "#}
    }
