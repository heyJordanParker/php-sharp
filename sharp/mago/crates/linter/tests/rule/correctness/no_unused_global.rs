use indoc::indoc;
use mago_linter::rule::NoUnusedGlobalRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = simple_unused_global,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function t(): void {
                global $forgottenthing;
            }
        "#}
    }

    test_lint_failure! {
        name = multiple_globals_some_unused,
        rule = NoUnusedGlobalRule,
        count = 1,
        code = indoc! {r#"
            <?php

            function f(): int {
                global $used, $unused;
                return $used;
            }
        "#}
    }

    test_lint_failure! {
        name = unused_global_in_closure,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            $cb = function (): void {
                global $forgotten;
            };
        "#}
    }

    test_lint_failure! {
        name = unused_global_in_method,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            class C {
                public function f(): void {
                    global $never;
                }
            }
        "#}
    }

    test_lint_failure! {
        name = global_only_referenced_inside_inner_function_definition_does_not_count,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function outer(): void {
                global $config;

                function inner(): void {
                    echo $config; // separate scope, does not satisfy outer global
                }
            }
        "#}
    }

    test_lint_success! {
        name = global_used_for_read,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function read(): mixed {
                global $config;
                return $config;
            }
        "#}
    }

    test_lint_success! {
        name = global_used_for_write,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function bump(): void {
                global $counter;
                $counter++;
            }
        "#}
    }

    test_lint_success! {
        name = global_used_in_compact,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function snapshot(): array {
                global $config;
                return compact('config');
            }
        "#}
    }

    test_lint_success! {
        name = global_captured_in_inner_closure_use_clause,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function lazy(): Closure {
                global $config;
                return function () use ($config) {
                    return $config;
                };
            }
        "#}
    }

    test_lint_success! {
        name = global_used_in_arrow_function,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function lazy(): Closure {
                global $config;
                return fn() => $config;
            }
        "#}
    }

    test_lint_success! {
        name = global_underscore_silenced,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                global $_unused;
            }
        "#}
    }

    test_lint_success! {
        name = extract_bails,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function f(array $data): void {
                global $config;
                extract($data);
            }
        "#}
    }

    test_lint_success! {
        name = variable_variable_bails,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                global $config;
                $name = 'config';
                $$name = 1;
            }
        "#}
    }

    test_lint_success! {
        name = global_unset_counts_as_use,
        rule = NoUnusedGlobalRule,
        code = indoc! {r#"
            <?php

            function reset_config(): void {
                global $config;
                unset($config);
            }
        "#}
    }
