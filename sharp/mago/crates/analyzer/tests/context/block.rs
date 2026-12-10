use crate::test_analysis;

test_analysis! {
    name = a_condition_that_assigns_a_variable_re_roots_the_references_to_its_members,
    code = "<?php
        final class Holder {
            public int $value = 0;
            public ?Holder $next = null;
        }

        function chain(Holder $x): int {
            $a = $x;
            $first = &$a->value;
            $second = &$first;

            if ($a = $x->next) {
                $first = 1;
            }

            return $second;
        }

        function fan(Holder $x): int {
            $a = $x;
            $first = &$a->value;
            $second = &$a->value;
            $third = &$first;

            if ($a = $x->next) {
                $first = 1;
            }

            return $second + $third;
        }

        function single(Holder $x): int {
            $a = $x;
            $first = &$a->value;
            $second = &$a->value;

            if ($a = $x->next) {
                $second = 2;
            }

            return $first;
        }
    "
}
