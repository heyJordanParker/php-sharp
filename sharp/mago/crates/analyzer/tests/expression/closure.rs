use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = inferred_closure_return_type,
    code = indoc! {"
            <?php

            /**
             * @param (Closure(): 'Hello, World!') $fn
             */
            function x(Closure $fn)
            {
                echo $fn();
            }

            x(function (): string { return 'Hello, World!'; });
            x(function () { return 'Hello, World!'; });
        "}
}

test_analysis! {
    name = closure_use,
    code = indoc! {"
            <?php

            /**
             * Converts the given value into a tuple.
             *
             * @template T
             *
             * @param T $value
             *
             * @return array{0: T, 1: T}
             */
            function to_tuple(mixed $value): array
            {
                return [$value, $value];
            }

            /**
             * @template T
             * @template U
             *
             * @param list<T> $list
             * @param (Closure(T): U) $callback
             *
             * @return list<U>
             */
            function map_list(array $list, Closure $callback): array
            {
                $result = [];
                foreach ($list as $item) {
                    $result[] = $callback($item);
                }

                return $result;
            }

            function i_take_int(int $_i): void
            {
            }

            $integers = [1, 2, 3, 4, 5];
            $tuples = map_list(
                $integers,
                /**
                 * @param int $value
                 *
                 * @return array{0: int, 1: int}
                 */
                function (mixed $value, $_f = null) use ($integers): array {
                    return [$value, $value];
                },
            );

            foreach ($tuples as $tuple) {
                i_take_int($tuple[0]);
                i_take_int($tuple[1]);
                i_take_int($tuple); // error.
            }
        "},
    issues = [
        IssueCode::InvalidArgument,
    ]
}

test_analysis! {
    name = get_current_closure,
    code = indoc! {"
            <?php

            class Closure {
                public static function getCurrent(): Closure
                {
                    exit(0);
                }
            }

            $fibaonacci =
                function (int $n): int {
                    if ($n <= 1) {
                        return $n;
                    }

                    $fibaonacci = Closure::getCurrent();

                    return $fibaonacci($n - 1) + $fibaonacci($n - 2);
                };

            echo $fibaonacci(10);
        "}
}

test_analysis! {
    name = get_current_closure_inside_function,
    code = indoc! {"
            <?php

            class Closure {
                public static function getCurrent(): Closure
                {
                    exit(0);
                }
            }

            function fibaonacci(int $n): int {
                if ($n <= 1) {
                    return $n;
                }

                $fibaonacci = Closure::getCurrent();

                return $fibaonacci($n - 1) + $fibaonacci($n - 2);
            }

            echo fibaonacci(10);
        "},
    issues = [
        IssueCode::InvalidStaticMethodCall,
        IssueCode::ImpossibleAssignment,
        IssueCode::UnevaluatedCode,
    ]
}

test_analysis! {
    name = get_current_closure_inside_method,
    code = indoc! {"
            <?php

            class Closure {
                public static function getCurrent(): Closure
                {
                    exit(0);
                }
            }

            class Foo {
                public function fibaonacci(int $n): int {
                    if ($n <= 1) {
                        return $n;
                    }

                    $fibaonacci = Closure::getCurrent();

                    return $fibaonacci($n - 1) + $fibaonacci($n - 2);
                }
            }

            echo (new Foo())->fibaonacci(10);
        "},
    issues = [
        IssueCode::InvalidStaticMethodCall,
        IssueCode::ImpossibleAssignment,
        IssueCode::UnevaluatedCode,
    ]
}

test_analysis! {
    name = get_current_closure_in_global_scope,
    code = indoc! {"
            <?php

            class Closure {
                public static function getCurrent(): Closure
                {
                    exit(0);
                }
            }

            $_fn = Closure::getCurrent();
        "},
    issues = [
        IssueCode::InvalidStaticMethodCall,
        IssueCode::ImpossibleAssignment,
    ]
}

test_analysis! {
    name = undefined_reference_capture,
    code = indoc! {"
            <?php

            $fn = function () use (&$value) { $value = 1; };
            $fn();
            echo $value;
        "},
}

test_analysis! {
    name = undefined_value_capture,
    code = indoc! {"
            <?php

            $fn = function () use ($value) { $value = 1; };
        "},
    issues = [
        IssueCode::UndefinedVariable,
        IssueCode::UndefinedVariableInClosureUse,
    ]
}
