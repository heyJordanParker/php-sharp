use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = array_literal_empty_square_brackets,
    code = indoc! {"
            <?php

            /**
             * @param array{} $_arr
             */
            function expect_empty_array(array $_arr): void {}

            $empty1 = [];
            expect_empty_array($empty1);
        "}
}

test_analysis! {
    name = array_literal_empty_array_keyword,
    code = indoc! {"
            <?php

            /**
             * @param array{} $_arr
             */
            function expect_empty_array(array $_arr): void {}

            $empty2 = array();
            expect_empty_array($empty2);
        "}
}

test_analysis! {
    name = array_literal_literal_int_keys_as_list,
    code = indoc! {r#"
            <?php

            /**
             * @param list<string> $_arr
             */
            function expect_list_of_strings(array $_arr): void {}

            $arr = [0 => "a", 1 => "b"];
            expect_list_of_strings($arr);
        "#}
}

test_analysis! {
    name = array_literal_literal_string_keys,
    code = indoc! {r#"
            <?php

            /**
             * @param array{"name": string, "age": int} $_arr
             */
            function expect_shape_person(array $_arr): void {}

            $arr = ["name" => "Alice", "age" => 30];
            expect_shape_person($arr);
        "#}
}

test_analysis! {
    name = array_literal_numeric_string_keys_coerced_to_int,
    code = indoc! {r#"
            <?php

            /**
             * @param array{123: bool, 456: bool} $_arr
             */
            function expect_numeric_string_keys(array $_arr): void {}

            $arr = ["123" => true, "456" => false];
            expect_numeric_string_keys($arr);
        "#}
}

test_analysis! {
    name = array_literal_null_key_becomes_empty_string,
    code = indoc! {r#"
            <?php

            /**
             * @param array{"": string} $_arr
             */
            function expect_null_key(array $_arr): void {}

            $arr = [null => "val_for_empty_string_key"];
            expect_null_key($arr);
        "#}
}

test_analysis! {
    name = array_literal_bool_keys_coerced_to_int,
    code = indoc! {r#"
            <?php

            /**
             * @param array{1: string, 0: string} $_arr
             */
            function expect_bool_keys(array $_arr): void {}

            $arr = [true => "is_true", false => "is_false"];
            expect_bool_keys($arr);
        "#}
}

test_analysis! {
    name = array_literal_float_keys_truncated_to_int,
    code = indoc! {r#"
            <?php

            /**
             * @param array{1: string, 2: string} $_arr
             */
            function expect_float_keys(array $_arr): void {}

            $arr = [1.7 => "val1", 2.0 => "val2"];
            expect_float_keys($arr);
        "#}
}

test_analysis! {
    name = array_literal_duplicate_literal_int_key,
    code = indoc! {"
            <?php

            /**
             * @param array{0: string} $_arr
             */
            function expect_single_string_at_0(array $_arr):void{}

            $arr = [0 => 'a', 0 => 'b'];
            expect_single_string_at_0($arr);
        "},
    issues = [IssueCode::DuplicateArrayKey]
}

test_analysis! {
    name = array_literal_duplicate_literal_string_key,
    code = indoc! {r#"
            <?php

            /**
             * @param array{"k":string} $_arr
             */
            function expect_k_string(array $_arr):void{}

            $arr = ["k" => 'a', "k" => 'b'];
            expect_k_string($arr);
        "#},
    issues = [IssueCode::DuplicateArrayKey]
}

test_analysis! {
    name = array_literal_duplicate_coerced_key,
    code = indoc! {"
            <?php

            /**
             * @param array{1:string} $_arr
             */
            function expect_one_string(array $_arr):void{}

            $arr = [true => 'a', 1 => 'b']; // true becomes 1, so '1' is duplicated
            expect_one_string($arr);
        "},
    issues = [IssueCode::DuplicateArrayKey]
}

test_analysis! {
    name = array_literal_simple_list_implicit_keys,
    code = indoc! {r#"
            <?php

            /** @param list<string> $_arr */
            function expect_list_of_strings(array $_arr): void {}

            $arr = ["alpha", "beta", "gamma"];
            expect_list_of_strings($arr);
        "#}
}

test_analysis! {
    name = array_literal_mixed_implicit_explicit_keys_maintaining_list,
    code = indoc! {r#"
            <?php

            /** @param array{0: string, 1: string, 2: string} $_arr */
            function expect_shape_list_three_strings(array $_arr): void {}

            $arr = [0 => "a", "b", 2 => "c"];
            expect_shape_list_three_strings($arr);
        "#}
}

test_analysis! {
    name = array_literal_mixed_implicit_explicit_keys_breaking_list,
    code = indoc! {r#"
            <?php

            /** @param array<array-key, string> $_arr */
            function expect_general_keyed_array_string_values(array $_arr): void {}

            $arr = ["key" => "a", "b"]; // "b" gets key 0, becomes keyed array
            expect_general_keyed_array_string_values($arr);
        "#}
}

test_analysis! {
    name = array_literal_spread_empty_array,
    code = indoc! {"
            <?php

            /** @param array{} $_arr */
            function expect_empty_array(array $_arr): void {}

            $empty = [];
            $arr = [...$empty];
            expect_empty_array($arr);
        "}
}

test_analysis! {
    name = array_literal_spread_list,
    code = indoc! {r#"
            <?php

            /** @param list<string> $_arr */
            function expect_list_of_strings(array $_arr): void {}

            $list = ["a", "b"];
            $arr = [...$list, "c"];
            expect_list_of_strings($arr); // Expects list<string>
        "#}
}

test_analysis! {
    name = array_literal_spread_keyed_array,
    code = indoc! {r#"
            <?php

            /** @param array<string, int> $_arr */
            function expect_map_string_to_int(array $_arr): void {}

            $keyed = ["x" => 1, "y" => 2];
            $arr = [...$keyed, "z" => 3];
            expect_map_string_to_int($arr);
        "#}
}

test_analysis! {
    name = array_literal_spread_non_iterable_int,
    code = indoc! {"
            <?php

            /** @param array<array-key, mixed> $_arr */
            function expect_empty_array(array $_arr): void {}

            $num = 123;
            $arr = [...$num];
            expect_empty_array($arr);
        "},
    issues = [IssueCode::InvalidArrayElement]
}

test_analysis! {
    name = array_literal_missing_element,
    code = indoc! {"
            <?php

            $arr = [1, , 3];
        "},
    issues = [IssueCode::InvalidArrayElement]
}

test_analysis! {
    name = array_literal_results_in_list_type,
    code = indoc! {"
            <?php

            /** @param list<int> $_arr */
            function expect_list_of_ints(array $_arr): void {}

            $arr = [10, 20, 30];
            expect_list_of_ints($arr);
        "}
}

test_analysis! {
    name = array_literal_results_in_keyed_array_string_keys,
    code = indoc! {r#"
            <?php

            /** @param array<string, bool> $_arr */
            function expect_map_string_to_bool(array $_arr): void {}

            $arr = ["a" => true, "b" => false];
            expect_map_string_to_bool($arr);
        "#}
}

test_analysis! {
    name = array_literal_results_in_keyed_array_mixed_keys,
    code = indoc! {r#"
            <?php

            /** @param array<array-key, int> $_arr */
            function expect_general_keyed_array_int_values(array $_arr): void {}

            $arr = [0 => 1, "a" => 2, 1 => 3];
            expect_general_keyed_array_int_values($arr);
        "#}
}

test_analysis! {
    name = list_array_comparison,
    code = indoc! {"
            <?php

            /**
             * @return array{0: 1, 1: 2, 2: 3, 3: 4, 4: 5}
             */
            function x(): array {
               exit();
            }

            /**
             * @param list<1|2|3|4|5> $_list
             */
            function take_list_ints(array $_list): void {
            }

            $list = x();
            take_list_ints($list);
        "}
}

test_analysis! {
    name = create_array_using_generic_key,
    code = indoc! {"
            <?php

            /**
             * @template K of array-key
             * @template V
             *
             * @param K $k
             * @param V $v
             *
             * @return non-empty-array<K, V>
             */
            function create_array($k, $v): array {
                return [$k => $v];
            }
        "},
}
