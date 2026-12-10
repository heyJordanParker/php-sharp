use indoc::indoc;
use mago_linter::rule::NoRedundantVariableRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = simple_unused_variable,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $a = 1;
                return;
            }
        "#}
    }

    test_lint_failure! {
        name = unused_assignment_with_side_effect_rhs,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $name = compute_something();
                return 'world';
            }
        "#}
    }

    test_lint_failure! {
        name = potential_by_ref_assignment_unused,
        rule = NoRedundantVariableRule,
        count = 2,
        code = indoc! {r#"
            <?php

            function f() {
                $a = bar($y);
            }
        "#}
    }

    test_lint_success! {
        name = used_variable_is_fine,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(string $name) {
                $greeting = "Hello, $name!";
                return $greeting;
            }
        "#}
    }

    test_lint_success! {
        name = underscore_prefix_silenced,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $_ = compute();
                $_ignored = compute2();
            }
        "#}
    }

    test_lint_success! {
        name = global_declaration_kept,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                global $config;
            }
        "#}
    }

    test_lint_success! {
        name = static_declaration_kept,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function next_id(): int {
                static $counter = 0;
                $counter++;
                return $counter;
            }
        "#}
    }

    test_lint_success! {
        name = compact_marks_named_locals_as_used,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $name = 'world';
                $age = 42;
                return compact('name', 'age');
            }
        "#}
    }

    test_lint_success! {
        name = extract_bails_function,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(array $data) {
                $local = 1;
                extract($data);
                return $local;
            }
        "#}
    }

    test_lint_success! {
        name = variable_variable_bails_function,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $name = 'foo';
                $$name = 1;
                return null;
            }
        "#}
    }

    test_lint_success! {
        name = if_else_branches_share_scope,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(bool $cond) {
                if ($cond) {
                    $msg = 'yes';
                } else {
                    $msg = 'no';
                }
                return $msg;
            }
        "#}
    }

    test_lint_success! {
        name = closure_use_clause_captures_outer,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $base = 10;
                $add = function (int $x) use ($base) {
                    return $x + $base;
                };
                return $add(5);
            }
        "#}
    }

    test_lint_success! {
        name = arrow_fn_captures_outer_variable,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $base = 10;
                $add = fn(int $x) => $x + $base;
                return $add(5);
            }
        "#}
    }

    test_lint_success! {
        name = anonymous_class_constructor_argument_counts_as_use,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            declare(strict_types=1);

            namespace Foo;

            function baz(array $options = []): object
            {
                $name = \uniqid("name-");

                return new class($name) {
                    public function __construct(private string $name)
                    {
                    }

                    public function getName(): string
                    {
                        return \sprintf("Hello %s!", $this->name);
                    }
                };
            }
        "#}
    }

    test_lint_failure! {
        name = catch_variable_unused,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                try {
                    return run();
                } catch (Throwable $e) {
                    return null;
                }
            }
        "#}
    }

    test_lint_failure! {
        name = foreach_value_unused,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(array $items) {
                $count = 0;
                foreach ($items as $item) {
                    $count++;
                }
                return $count;
            }
        "#}
    }

    test_lint_success! {
        name = unset_counts_as_use,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f() {
                $tmp = compute();
                unset($tmp);
            }
        "#}
    }

    test_lint_success! {
        name = foreach_loop_wraparound_read,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(array $items): void {
                $shown = false;
                foreach ($items as $item) {
                    if (!$shown) {
                        echo "header\n";
                        $shown = true;
                    }
                    echo $item, "\n";
                }
            }
        "#}
    }

    test_lint_success! {
        name = while_loop_wraparound_read,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                $i = 0;
                $seen = false;
                while ($i < 10) {
                    if (!$seen) {
                        echo "first\n";
                        $seen = true;
                    }
                    $i++;
                }
            }
        "#}
    }

    test_lint_success! {
        name = do_while_loop_wraparound_read,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                $seen = false;
                do {
                    if (!$seen) {
                        echo "first\n";
                        $seen = true;
                    }
                } while (random_int(0, 1));
            }
        "#}
    }

    test_lint_success! {
        name = for_loop_wraparound_read,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                $seen = false;
                for ($i = 0; $i < 10; $i++) {
                    if (!$seen) {
                        echo "first\n";
                        $seen = true;
                    }
                }
            }
        "#}
    }

    test_lint_failure! {
        name = unused_variable_inside_loop,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(array $items): void {
                foreach ($items as $item) {
                    $unused = 1;
                    echo $item, "\n";
                }
            }
        "#}
    }

    test_lint_failure! {
        name = body_writes_only_value_never_read,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(array $items): void {
                foreach ($items as $item) {
                    $tmp = compute();
                    echo $item;
                }
            }
        "#}
    }

    test_lint_success! {
        name = nested_loop_running_totals_observed_on_next_iteration,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            /**
             * @param array<string, array<int, int>> $uploads
             */
            function tally(array $uploads, int $left_files, int $left_bytes): void {
                $files = 0;
                $bytes = 0;

                foreach ($uploads as $list) {
                    foreach ($list as $size) {
                        if ($files >= $left_files) {
                            continue;
                        }
                        $b = (int) $size;
                        if (($b + $bytes) > $left_bytes) {
                            continue;
                        }
                        ++$files;
                        $bytes += $b;
                    }
                }
            }
        "#}
    }

    test_lint_success! {
        name = for_loop_condition_observes_body_write_on_wraparound,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            /** @param array<int> $par */
            function test(array &$par): void
            {
                $cnt = count($par);

                for ($i = 0; $i < $cnt; $i++) {
                    if (0 == mt_rand(0, 10)) {
                        $par[] = mt_rand(100, 200);
                        $cnt = count($par);
                    }
                }
            }
        "#}
    }

    test_lint_success! {
        name = while_loop_condition_observes_body_write_on_wraparound,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function f(): void {
                $items = [];
                $count = 0;
                while ($count < 10) {
                    $items[] = $count;
                    $count = count($items);
                }
            }
        "#}
    }

    test_lint_success! {
        name = passing_this_as_argument_is_not_flagged,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use SplObjectStorage;

            final class Foo {
                public function bar(SplObjectStorage $storage): void {
                    $storage->attach($this);
                }
            }
        "#}
    }

    test_lint_success! {
        name = this_passed_in_non_static_closure,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            class C {
                public function go(): void {
                    $fn = function () { return get_class($this); };
                    $fn();
                }
            }
        "#}
    }

    test_lint_success! {
        name = closure_by_ref_capture_does_not_flag_outer_assignment,
        rule = NoRedundantVariableRule,
        code = indoc! {r#"
            <?php

            function test(array &$par): void {
                $todo = [42 => [1 => 0]];

                $rec = function (int $parent) use (&$todo): array {
                    $out = [];
                    if (isset($todo[$parent])) {
                        foreach ($todo[$parent] as $e => $_dummy) {
                            $out[$e] = $e;
                        }
                    }
                    return $out;
                };

                $par['struct'] = $rec(123);
            }
        "#}
    }
