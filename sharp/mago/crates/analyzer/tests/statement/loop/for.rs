use indoc::indoc;

use crate::test_analysis;

test_analysis! {
    name = for_loop_is_entered_al_least_once,
    code = indoc! {"
            <?php

            /**
             * @template T
             *
             * @param int<1, max> $size
             * @param (Closure(int): T) $factory
             *
             * @return non-empty-list<T>
             */
            function reproduce(int $size, Closure $factory): array {
                $result = [];
                for ($i = 1; $i <= $size; $i++) {
                    $result[] = $factory($i);
                }

                return $result;
            }
        "},
}
