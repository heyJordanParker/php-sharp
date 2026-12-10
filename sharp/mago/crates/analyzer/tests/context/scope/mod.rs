use crate::test_analysis;
use mago_analyzer::code::IssueCode;
use mago_analyzer::settings::Settings;

test_analysis! {
    name = assigning_a_variable_drops_what_was_known_about_its_members,
    code = "<?php
        final class Holder {
            public ?int $value = null;
            public ?Holder $next = null;
        }

        function reassigned(Holder $holder, Holder $other): int {
            if ($holder->value !== null) {
                $holder = $other;

                return $holder->value;
            }

            return 0;
        }

        function a_sibling_reassigned(Holder $holder, Holder $holder_two): int {
            if ($holder->value !== null) {
                $holder_two = $holder;

                return $holder->value;
            }

            return 0;
        }

        function a_longer_name_reassigned(Holder $holder, Holder $holderTwo): int {
            if ($holder->value !== null) {
                $holderTwo = $holder;

                return $holder->value;
            }

            return $holderTwo->value ?? 0;
        }

        function a_nested_member_reassigned(Holder $holder, Holder $other): int {
            if ($holder->next !== null && $holder->next->value !== null) {
                $holder->next = $other;

                return $holder->next->value;
            }

            return 0;
        }
    ",
    issues = [
        IssueCode::InvalidReturnStatement,
        IssueCode::NullableReturnStatement,
        IssueCode::InvalidReturnStatement,
        IssueCode::NullableReturnStatement,
    ]
}

test_analysis! {
    name = assigning_the_index_of_an_array_drops_what_was_known_about_that_element,
    settings = Settings { allow_possibly_undefined_array_keys: false, ..Default::default() },
    code = "<?php
        /** @param array<string, int> $map */
        function index_reassigned(array $map, string $name): int {
            if (isset($map[$name])) {
                $name = 'other';

                return $map[$name];
            }

            return 0;
        }

        /** @param array<string, int> $map */
        function another_variable_reassigned(array $map, string $name): int {
            if (isset($map[$name])) {
                $names = 'other';
                echo $names;

                return $map[$name];
            }

            return 0;
        }
    ",
    issues = [IssueCode::PossiblyUndefinedStringArrayIndex]
}
