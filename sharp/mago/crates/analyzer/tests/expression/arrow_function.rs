use indoc::indoc;

use crate::test_analysis;

test_analysis! {
    name = concat_operator_test,
    code = indoc! {"
            <?php

            function i_take_float(float $_f): void {}
            function i_take_string(string $_s): void {}

            /**
             * @template T
             * @template U
             *
             * @param list<T> $list
             * @param (Closure(T): U) $callback
             *
             * @return list<U>
             */
            function map_vector(array $list, Closure $callback): array
            {
                $result = [];
                foreach ($list as $item) {
                    $result[] = $callback($item);
                }

                return $result;
            }

            $integers = [1, 2, 3];
            $strings = map_vector($integers, fn(int $i): string => (string) $i);
            $floats = map_vector($integers, fn(int $i): float => (float) $i);

            foreach ($strings as $s) {
                i_take_string($s);
            }

            foreach ($floats as $f) {
                i_take_float($f);
            }
        "}
}

test_analysis! {
    name = returns_typed_closure_arrow,
    code = indoc! {"
            <?php

            /**
             * @param (Closure(int): int) $f
             * @param (Closure(int): int) $g
             *
             * @return (Closure(int): int)
             */
            function foo(Closure $f, Closure $g): Closure {
                return fn(int $x): int => $f($g($x));
            }
        "}
}

test_analysis! {
    name = inferred_arrow_function_return_type,
    code = indoc! {"
            <?php

            /**
             * @param (Closure(): 'Hello, World!') $fn
             */
            function x(Closure $fn)
            {
                echo $fn();
            }

            x(fn(): string => 'Hello, World!');
            x(fn() => 'Hello, World!');
        "}
}

test_analysis! {
    name = arrow_function_returns_never,
    code = indoc! {"
            <?php

            function i_never_return(): never {
                while (true) {
                    // Infinite loop
                }
            }

            /**
             * @param (Closure(): never) $task
             * @return never
             */
            function run(Closure $task): never {
                $task();
            }

            run(fn(): never => i_never_return());
        "}
}

test_analysis! {
    name = arrow_function_templates,
    code = indoc! {"
            <?php

            function i_take_int(int $_i): void {}
            function i_take_float(float $_f): void {}
            function i_take_string(string $_s): void {}

            /**
             * @template T
             * @template U
             *
             * @param list<T> $list
             * @param (Closure(T): U) $callback
             *
             * @return list<U>
             */
            function map_vector(array $list, Closure $callback): array {
                $result = [];
                foreach ($list as $item) {
                    $result[] = $callback($item);
                }
                return $result;
            }

            /**
             * @template T
             * @template U
             *
             * @param T $item
             * @param (Closure(T): U) $callback
             *
             * @return array{'before': T, 'after': U}
             */
            function cap(mixed $item, Closure $callback): array {
                return ['before' => $item, 'after' => $callback($item)];
            }

            $mapper =
                /**
                 * @template T
                 * @template U
                 *
                 * @param list<T> $list
                 * @param (Closure(T): U) $callback
                 *
                 * @return list<array{'before': T, 'after': U}>
                 */
                fn(array $list, Closure $callback): array => map_vector(
                    $list,
                    /**
                     * @param T $item
                     * @return array{'before': T, 'after': U}
                     */
                    fn($item) => cap($item, $callback),
                );

            $integers = [1, 2, 3];
            foreach ($mapper($integers, fn(int $i): float => (float) $i) as $item) {
                i_take_int($item['before']);
                i_take_float($item['after']);
            }

            foreach ($mapper($integers, fn(int $i): string => (string) $i) as $item) {
                i_take_int($item['before']);
                i_take_string($item['after']);
            }
        "}
}
