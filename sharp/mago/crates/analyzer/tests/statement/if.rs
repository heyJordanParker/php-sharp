use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = conditional_negation,
    code = indoc! {"
            <?php

            /**
             * @param int<0, max> $offset
             *
             * @return false|int<0, max>
             */
            function strpos(string $haystack, string $needle, int $offset = 0): false|int
            {
                return strpos($haystack, $needle, $offset);
            }

            /**
             * @param int<0, max> $offset
             *
             * @return null|int<0, max>
             */
            function search1(string $haystack, string $needle, int $offset = 0): null|int
            {
                if ('' === $needle) {
                    return null;
                }

                if (false === ($pos = strpos($haystack, $needle, $offset))) {
                    return null;
                } else {
                    return $pos;
                }
            }

            /**
             * @param int<0, max> $offset
             *
             * @return null|int<0, max>
             */
            function search2(string $haystack, string $needle, int $offset = 0): null|int
            {
                if ('' === $needle) {
                    return null;
                }

                if (false === ($pos = strpos($haystack, $needle, $offset))) {
                    $_tmp = null;
                } else {
                    $_tmp = $pos;
                }

                return $_tmp;
            }
        "},
}

test_analysis! {
    name = simple_if_statement,
    code = indoc! {r#"
            <?php

            $a = 1;
            $b = 2;

            if ($a > $b) {
                echo "a is greater than b";
            } elseif ($a < $b) {
                echo "a is less than b";
            } else {
                echo "a is equal to b";
            }
        "#},
    issues = [
        IssueCode::ImpossibleCondition, // `if ($a > $b)` is never executed
        IssueCode::RedundantComparison, // `$a > $b` is always false
        IssueCode::RedundantCondition, // `if ($a < $b)` is always executed
        IssueCode::RedundantComparison, // `$a < $b` is always true
    ],
}

test_analysis! {
    name = if_narrowing_string_or_null_to_string,
    code = indoc! {"
            <?php
            function takes_string(string $_s): void {}

            function process_string_or_null(?string $input): void {
                if ($input !== null) {
                    takes_string($input);
                }
            }
        "},
}

test_analysis! {
    name = if_else_different_assignments_widening,
    code = indoc! {r#"
            <?php

            /** @param int|string $_is */
            function takes_int_or_string(mixed $_is): void {}

            function get_int_or_string(bool $condition): void {
                if ($condition) {
                    $value = "hello";
                } else {
                    $value = 123;
                }

                takes_int_or_string($value);
            }
        "#},
}

test_analysis! {
    name = if_var_becomes_never_due_to_impossible_condition,
    code = indoc! {"
            <?php
            function takes_string(string $_s): void {}

            /** @param 'a' $input */
            function test_var_becomes_never(string $input): void {
                if ($input !== 'a') {
                    // $input is 'a' and $input is not 'a' => impossible
                    // so $input is 'never' in this block
                    takes_string($input);
                }
            }
        "},
    issues = [
        IssueCode::RedundantComparison,
        IssueCode::ImpossibleCondition,
        IssueCode::NoValue,
    ],
}

test_analysis! {
    name = if_var_narrowed_then_used_after_with_original_possibilities,
    code = indoc! {"
            <?php
            /** @param 'a'|'b' $_ab */
            function expect_a_or_b(string $_ab): void {
                if ($_ab === 'a') {
                    expect_a($_ab);
                } else {
                    expect_b($_ab);
                }

                expect_a_or_b($_ab); // $_ab is still 'a'|'b' here
            }

            /** @param 'a' $_a */
            function expect_a(string $_a): void {}

            /** @param 'b' $_b */
            function expect_b(string $_b): void {}

        "},
}

test_analysis! {
    name = if_assign_in_condition_and_used_after,
    code = indoc! {r#"
            <?php

            /** @param 'hello' $_s */
            function takes_string(string $_s): void {}

            /** @param null $_n */
            function takes_null($_n): void {}

            /** @param 'hello'|null $_sn */
            function takes_string_or_null(?string $_sn): void {
                if ($_sn !== null) {
                    takes_string($_sn);
                } else {
                    takes_null($_sn);
                }
            }

            /** @param bool $cond */
            function test_assign_in_cond_used_after(bool $cond): void {
                if ($cond) {
                    $val = "hello";
                } else {
                    $val = null;
                }

                if ($val) {
                    takes_string($val); // $val is "hello" here
                }

                takes_string_or_null($val); // $val is "hello"|null here
            }
        "#},
}

test_analysis! {
    name = if_condition_on_array_element_type,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string(string $_s): void {}

            /** @param array{'data': string|int} $arr */
            function test_array_element_condition(array $arr): void {
                if ($arr['data'] === "text") {
                    takes_string($arr['data']);
                }
            }
        "#},
}

test_analysis! {
    name = if_array_is_not_empty_narrowing,
    code = indoc! {"
            <?php
            /** @param non-empty-array<int, string> $_non_empty_arr */
            function expect_non_empty_arr(array $_non_empty_arr): void {}

            /** @param array<int, string> $input_arr */
            function process_array_check_not_empty(array $input_arr): void {
                if ($input_arr !== []) {
                    expect_non_empty_arr($input_arr);
                }
            }
        "},
    issues = []
}

test_analysis! {
    name = if_array_is_empty_narrowing,
    code = indoc! {"
            <?php

            /** @param array{} $_empty_arr */
            function expect_empty_arr(array $_empty_arr): void {}

            /** @param array<int, string> $input_arr */
            function process_array_check_empty(array $input_arr): void {
                if ($input_arr === []) {
                    expect_empty_arr($input_arr);
                }
            }
        "},
}

test_analysis! {
    name = if_else_both_define_var_type_is_union,
    code = indoc! {"
            <?php
            /** @param 1|2 $_one_or_two */
            function expect_one_or_two(int $_one_or_two): void {}

            function test_defined_in_both_if_else(bool $condition): void {
                if ($condition) {
                    $num = 1;
                } else {
                    $num = 2;
                }

                expect_one_or_two($num);
            }
        "},
}

test_analysis! {
    name = if_variable_defined_only_in_if_is_possibly_undefined_after,
    code = indoc! {r#"
            <?php
            /** @param string|null $_s */
            function expect_string_or_null(?string $_s): void {}

            function test_defined_in_if(bool $condition): void {
                if ($condition) {
                    $message = "defined";
                } else {
                    $message = null;
                }

                expect_string_or_null($message);
            }
        "#},
}

test_analysis! {
    name = if_not_exhaustive_union_remains_union,
    code = indoc! {r#"
            <?php
            /** @param 'a'|'b'|'c' $_abc */
            function expect_abc(string $_abc): void {}

            /** @param 'a' $_a */
            function expect_a(string $_a): void {}

            /** @param 'a'|'b'|'c' $input */
            function test_not_exhaustive_union(string $input): void {
                if ($input === "a") {
                    expect_a($input);
                }

                // $input is still 'a'|'b'|'c' after this if block
                expect_abc($input);
            }
        "#},
}

test_analysis! {
    name = if_else_exhaustive_literal_union,
    code = indoc! {"
            <?php

            /** @param 'x'|'y' $_s */
            function expect_x_or_y(string $_s): void {}

            /** @param 'z' $_z_only */
            function expect_z_only(string $_z_only): void {}

            /** @param 'x'|'y'|'z' $_xyz */
            function expect_xyz(string $_xyz): void {}

            /** @param 'x'|'y'|'z' $input */
            function test_exhaustive_literal_union(string $input): void {
                if ($input === 'x' || $input === 'y') {
                    $result = $input;
                    expect_x_or_y($result);
                } else {
                    $result = 'z';
                    expect_z_only($input);
                }

                expect_xyz($result);
                expect_x_or_y($result);
            }
        "},
    issues = [
        IssueCode::PossiblyInvalidArgument, // `expect_x_or_y` expects 'x'|'y', but $result is 'x'|'y'|'z'
    ]
}

test_analysis! {
    name = if_or_condition_lhs,
    code = indoc! {"
            <?php

            /** @param 'text'|'other' $_s */
            function takes_string(string $_s): void
            {
            }

            /** @param string|int $input */
            function test_or_lhs_true($input): void
            {
                if ($input === 'other' || $input === 'text') {
                    takes_string($input);
                }

                if ($input === 'text') {
                    takes_string($input);
                }

                if ($input === 'other') {
                    takes_string($input);

                    if ($input === 'text') {
                        takes_string($input);
                    }
                }
            }

            test_or_lhs_true('text');
        "},
    issues = [
        IssueCode::RedundantComparison, // `$input === 'text'` is always true
        IssueCode::ImpossibleCondition, // `if ($input === 'text')` is never executed
        IssueCode::NoValue, // `takes_string($input)` is called with 'never' type
    ]
}

test_analysis! {
    name = if_and_condition_lhs_false_makes_whole_false,
    code = indoc! {r#"
            <?php
            /** @param 'text' $_s */
            function takes_string_unreachable(string $_s): void {}

            /** @param string|null $input */
            function test_and_lhs_false($input): void {
                if ($input !== null && $input === "text") {
                    takes_string_unreachable($input);
                }
            }

            test_and_lhs_false(null);
        "#}
}

test_analysis! {
    name = if_assignment_in_condition_nullable_string,
    code = indoc! {"
            <?php

            function get_string_or_null(): null|string
            {
                return null;
            }

            function takes_string(string $_s): void
            {
            }

            function takes_null(null $_n): void
            {
            }

            function takes_string_or_null(null|string $_s): void
            {
            }

            function test_assignment_in_condition_is_maybe_null(): void
            {
                if (($message = get_string_or_null()) !== null) {
                    takes_string($message);
                } else {
                    takes_null($message);
                }

                takes_string_or_null($message);
            }
        "},
    issues = []
}

test_analysis! {
    name = if_assignment_in_condition_always_false_literal_empty_string,
    code = indoc! {r#"
            <?php

            /** @param non-empty-string $_s */
            function takes_non_empty_string(string $_s): void
            {
            }

            /** @param '' $_s */
            function takes_empty_string(string $_s): void
            {
            }

            function test_assignment_in_condition_is_falsy(): void
            {
                if ($message = "") {
                    takes_non_empty_string($message);
                } else {
                    takes_empty_string($message);
                }
            }
        "#},
    issues = [
        IssueCode::ImpossibleCondition, // `if ($message = "")` is never executed
        IssueCode::NoValue, // `takes_string($message)` is called with 'never' type
    ]
}

test_analysis! {
    name = nested_if_deep_narrowing_nullable_union,
    code = indoc! {"
            <?php

            /** @param 'target' $_s */
            function expect_target_string(string $_s): void {}

            /** @param array{'data': array{'value': 'target'|'other'|null }|null}|null $obj */
            function process_deep_nullable_union($obj): void {
                if ($obj !== null) {
                    if ($obj['data'] !== null) {
                        if ($obj['data']['value'] === 'target') {
                            expect_target_string($obj['data']['value']);
                        }
                    }
                }
            }
        "}
}

test_analysis! {
    name = if_impossible_condition_literal_false,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_unreachable(string $_s): void {}

            function test_impossible_literal_false(): void {
                if (false) {
                    takes_string_unreachable("unreachable");
                }
            }
        "#},
    issues = [
        IssueCode::ImpossibleCondition, // `if (false)` is never executed
    ]
}

test_analysis! {
    name = if_redundant_condition_literal_true,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_reachable(string $_s): void {}
            function test_redundant_literal_true(): void {
                if (true) {
                    takes_string_reachable("always_reached");
                }
            }
        "#},
    issues = [
        IssueCode::RedundantCondition, // `if (true)` is always executed
    ]
}

test_analysis! {
    name = if_impossible_condition_var_is_a_and_b,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_unreachable(string $_s): void {}

            /** @param 'a'|'b' $input */
            function test_var_a_and_b(string $input): void {
                if ($input === 'a' && $input === 'b') {
                    takes_string_unreachable("unreachable");
                }
            }
        "#},
    issues = [
        IssueCode::RedundantComparison, // `$input === 'b'` is always false after `$input === 'a'`
        IssueCode::RedundantLogicalOperation, // `$input === 'a' && $input === 'b'` is false because `$input === 'b'` is false.
        IssueCode::ImpossibleCondition, // `if ($input === 'a' && $input === 'b')` is never executed
    ]
}

test_analysis! {
    name = if_else_redundant_check_in_else_for_null,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_unreachable(string $_s): void {}

            /** @param string|null $input */
            function test_redundant_else_check_is_null($input): void {
                if ($input === null) {
                    // $input is null
                } else {
                    // $input is string here
                    if ($input === null) { // Impossible here
                        takes_string_unreachable("unreachable_in_else");
                    }
                }
            }
        "#},
    issues = [
        IssueCode::RedundantComparison, // `$input === null` is always false in the else block
        IssueCode::ImpossibleCondition, // `if ($input === null)` in the else block is never executed
    ]
}

test_analysis! {
    name = if_always_falsy_type_is_null,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_unreachable(string $_s): void {}
            function test_always_falsy_is_null(): void {
                $val = null;
                if ($val) { // null is always falsy
                    takes_string_unreachable("unreachable");
                }
            }
        "#},
    issues = [
        IssueCode::ImpossibleCondition, // `if ($val)` is never executed because $val is null
    ]
}

test_analysis! {
    name = if_always_truthy_type_is_non_empty_string_literal,
    code = indoc! {r#"
            <?php
            /** @param string $_s */
            function takes_string_reachable(string $_s): void {}
            function test_always_truthy_non_empty_string(): void {
                $val = "hello";
                if ($val) { // "hello" is always truthy
                    takes_string_reachable("always_reached");
                }
            }
        "#},
    issues = [
        IssueCode::RedundantCondition, // `if ($val)` is always executed because $val is truthy
    ]
}

test_analysis! {
    name = formula_generated,
    code = indoc! {"
            <?php

            final class Tokenizer
            {
                public static function isSpecial(string $char): bool
                {
                    if (
                        $char === '<' ||
                            $char === '>' ||
                            $char === '|' ||
                            $char === '?' ||
                            $char === ',' ||
                            $char === '{' ||
                            $char === '}' ||
                            $char === '[' ||
                            $char === ']' ||
                            $char === '(' ||
                            $char === ')' ||
                            $char === ' ' ||
                            $char === '&' ||
                            $char === '='
                    ) {
                        return true;
                    } else {
                        return false;
                    }
                }
            }
        "},
}

test_analysis! {
    name = eliminate_null_from_variable,
    code = indoc! {"
            <?php

            function get_maybe_null(): ?string {
                return null;
            }

            /**
             * @template T
             * @param T $value
             * @return T
             */
            function identity(mixed $value): mixed {
                return $value;
            }

            function eliminate_null1(): string {
                $var = get_maybe_null();
                if ($var === null) {
                    return '';
                }

                return identity($var);
            }

            function eliminate_null2(): string {
                $var = get_maybe_null();
                if (null === $var) {
                    return '';
                }

                return identity($var);
            }

            function eliminate_null3(): string {
                $var = get_maybe_null();
                if ($var !== null) {
                    return identity($var);
                }

                return '';
            }

            function eliminate_null4(): string {
                $var = get_maybe_null();
                if (null !== $var) {
                    return identity($var);
                }

                return '';
            }
        "},
}

test_analysis! {
    name = remove_enum_case_in_else,
    code = indoc! {r#"
            <?php

            enum Color
            {
                case Transparent;
                case Black;
                case White;
                case Red;
                case Green;
                case Blue;
            }

            function get_rgba_1(Color $color): string
            {
                if ($color === Color::Transparent) {
                    return 'rgba(0, 0, 0, 0)';
                }

                [$r, $g, $b] = match ($color) {
                    Color::Black => ['0', '0', '0'],
                    Color::White => ['255', '255', '255'],
                    Color::Red => ['255', '0', '0'],
                    Color::Green => ['0', '255', '0'],
                    Color::Blue => ['0', '0', '255'],
                };

                return "rgba($r, $g, $b, 1)";
            }

            function get_rgba_2(Color $color): string
            {
                if (Color::Transparent === $color) {
                    return 'rgba(0, 0, 0, 0)';
                }

                [$r, $g, $b] = match ($color) {
                    Color::Black => ['0', '0', '0'],
                    Color::White => ['255', '255', '255'],
                    Color::Red => ['255', '0', '0'],
                    Color::Green => ['0', '255', '0'],
                    Color::Blue => ['0', '0', '255'],
                };

                return "rgba($r, $g, $b, 1)";
            }

            function get_rgba_3(Color $color): string
            {
                if (Color::Transparent !== $color) {
                    [$r, $g, $b] = match ($color) {
                        Color::Black => ['0', '0', '0'],
                        Color::White => ['255', '255', '255'],
                        Color::Red => ['255', '0', '0'],
                        Color::Green => ['0', '255', '0'],
                        Color::Blue => ['0', '0', '255'],
                    };

                    return "rgba($r, $g, $b, 1)";
                }

                return 'rgba(0, 0, 0, 0)';
            }

            function get_rgba_4(Color $color): string
            {
                if ($color !== Color::Transparent) {
                    [$r, $g, $b] = match ($color) {
                        Color::Black => ['0', '0', '0'],
                        Color::White => ['255', '255', '255'],
                        Color::Red => ['255', '0', '0'],
                        Color::Green => ['0', '255', '0'],
                        Color::Blue => ['0', '0', '255'],
                    };

                    return "rgba($r, $g, $b, 1)";
                }

                return 'rgba(0, 0, 0, 0)';
            }
        "#},
}

test_analysis! {
    name = if_condition_is_too_complex,
    code = indoc! {"
            <?php

            function is_special_case(int $id, int $count, float $score, float $threshold, bool $is_active, bool $is_admin, string $name, string $role, string $permission, string $category): bool {
                if (
                    ($id > 1000 && $count < 5 || $score >= 99.5 && $threshold < $score || $name === 'azjezz' && $role !== 'guest') &&
                    ($is_active && !$is_admin || $permission === 'write' && ($category === 'critical' || $category === 'urgent')) ||
                    !($count === 0 || $id < 0) && (
                        $role === 'admin' && $is_admin ||
                        $name !== 'guest' && $permission !== 'none' ||
                        ($score - $threshold) > 5.0 && $count > 1
                    ) && (
                        $category === 'general' || $category === 'special' ||
                        ($is_active && $is_admin && $id % 2 === 0) ||
                        ($name !== 'system' && $role !== 'user' && $score < 50.0)
                    ) || (
                        $id < 0 && $count > 100 ||
                        ($score < 10.0 && $threshold > 20.0) ||
                        ($is_active && $is_admin && $name === 'root') ||
                        ($role === 'guest' && $permission === 'read' && $category === 'public')
                    )
                ) {
                    return true;
                }

                return false;
            }
        "},
    issues = [
        IssueCode::ConditionIsTooComplex,
    ]
}

test_analysis! {
    name = elseif_condition_is_too_complex,
    code = indoc! {"
            <?php

            function is_special_case(int $id, int $count, float $score, float $threshold, bool $is_active, bool $is_admin, string $name, string $role, string $permission, string $category): bool {
                if ($id === 0 && $name === 'admin' && $role === 'system') {
                    return true;
                } elseif (
                    ($id > 1000 && $count < 5 || $score >= 99.5 && $threshold < $score || $name === 'azjezz' && $role !== 'guest') &&
                    ($is_active && !$is_admin || $permission === 'write' && ($category === 'critical' || $category === 'urgent')) ||
                    !($count === 0 || $id < 0) && (
                        $role === 'admin' && $is_admin ||
                        $name !== 'guest' && $permission !== 'none' ||
                        ($score - $threshold) > 5.0 && $count > 1
                    ) && (
                        $category === 'general' || $category === 'special' ||
                        ($is_active && $is_admin && $id % 2 === 0) ||
                        ($name !== 'system' && $role !== 'user' && $score < 50.0)
                    ) || (
                        $id < 0 && $count > 100 ||
                        ($score < 10.0 && $threshold > 20.0) ||
                        ($is_active && $is_admin && $name === 'root') ||
                        ($role === 'guest' && $permission === 'read' && $category === 'public')
                    )
                ) {
                    return true;
                }

                return false;
            }
        "},
    issues = [
        IssueCode::ConditionIsTooComplex,
    ]
}
