use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = correctly_identifies_non_empty_string_from_expression,
    code = indoc! {r#"
            <?php

            /**
             * @param non-empty-string $x
             * @return non-empty-string
             */
            function x(string $x): string
            {
                return "$x";
            }
        "#}
}

test_analysis! {
    name = correctly_identifies_literal_strings_from_expression,
    code = indoc! {r#"
            <?php

            /**
             * @param 'X' $x
             * @param 'Y' $y
             * @return 'Hello, X and Y!'
             */
            function hello(string $x, string $y): string
            {
                return "Hello, $x and $y!";
            }
        "#}
}

test_analysis! {
    name = composite_string_all_literal_parts_non_empty,
    code = indoc! {r#"
            <?php

            /** @return "Hello world!" */
            function get_greeting(): string {
                $name = "world";
                return "Hello $name!";
            }
        "#}
}

test_analysis! {
    name = composite_string_all_literal_parts_can_be_empty,
    code = indoc! {r#"
            <?php
            /**
             * @param ""|literal-string $name
             * @return literal-string
             */
            function get_greeting_optional_name(string $name): string {
                return "Hello $name";
            }

            /**
             * @param ""|"user" $name_part
             * @return non-empty-literal-string
             */
            function get_prefix_maybe(string $name_part, bool $flag): string {
                 $prefix = "";
                 if ($flag) {
                    $prefix = "prefix";
                }

                return "$prefix-$name_part";
            }

            /**
             * @param ""|"A" $p1
             * @param ""|"B" $p2
             * @return literal-string
             */
            function combine_optional_parts(string $p1, string $p2): string {
                return "$p1$p2";
            }
        "#}
}

test_analysis! {
    name = composite_string_part_type_unknown,
    code = indoc! {r#"
            <?php

            /** @return non-empty-string */
            function get_string_with_unknown_part(): string {
                return "Value: $undefinedVar";
            }
        "#},
    issues = [
        IssueCode::UndefinedVariable,
    ]
}

test_analysis! {
    name = composite_string_array_to_string,
    code = indoc! {r#"
            <?php

            /** @return 'Array: Array' */
            function get_string_with_array(): string {
                $arr = [1, 2];
                return "Array: $arr";
            }
        "#},
    issues = [
        IssueCode::ArrayToStringConversion,
    ]
}

test_analysis! {
    name = composite_string_object_no_to_string,
    code = indoc! {r#"
            <?php

            class MySimpleClass {}

            /** @return non-empty-string */
            function get_string_with_object(MySimpleClass $obj): string {
                return "Object: $obj";
            }
        "#},
    issues = [
        IssueCode::InvalidTypeCast,
    ]
}

test_analysis! {
    name = composite_string_null_interpolated,
    code = indoc! {r#"
            <?php

            /** @return 'Value: ' (literal) */
            function get_string_with_null(): string {
                $val = null;
                return "Value: $val";
            }
        "#},
}

test_analysis! {
    name = composite_string_bools_interpolated,
    code = indoc! {r#"
            <?php

            /** @return 'T:1 F:' (literal) */
            function get_string_with_bools(): string {
                $t = true;
                $f = false;

                return "T:$t F:$f";
            }
        "#},
}

test_analysis! {
    name = composite_string_all_empty_literals,
    code = indoc! {r#"
            <?php

            /** @return "" (literal) */
            function get_empty_string_from_parts(): string {
                $a = "";
                $b = "";
                return "$a$b";
            }
        "#}
}

test_analysis! {
    name = composite_string_literal_and_general_string_non_empty,
    code = indoc! {r#"
            <?php

            /**
             * @param string $name
             * @return non-empty-string
             */
            function greet(string $name): string {
                return "Hello $name!";
            }
        "#}
}

test_analysis! {
    name = composite_string_literal_and_non_empty_string,
    code = indoc! {r#"
            <?php

            /**
             * @param non-empty-string $name
             * @return non-empty-string
             */
            function greet_strong(string $name): string {
                return "User: $name";
            }
        "#}
}

test_analysis! {
    name = composite_string_dynamic_could_be_empty,
    code = indoc! {r#"
            <?php
            /**
             * @param string $middlePart
             * @return string
             */
            function frame_string(string $middlePart): string {
                return "$middlePart";
            }
        "#},
}

test_analysis! {
    name = composite_string_literal_zero_string,
    code = indoc! {r#"
            <?php

            /** @return 'Count: 0' */
            function get_count_zero_string(): string {
                $countStr = "0";
                return "Count: $countStr";
            }
        "#},
}

test_analysis! {
    name = composite_string_int_interpolated,
    code = indoc! {r#"
            <?php

            /** @return 'Age: 25' */
            function describe_age(): string {
                $age = 25;
                return "Age: $age";
            }
        "#},
}

test_analysis! {
    name = composite_string_float_interpolated,
    code = indoc! {r#"
            <?php

            /** @return 'Price: 10.99' */
            function describe_price(): string {
                $price = 10.99;
                return "Price: $price";
            }
        "#},
}

test_analysis! {
    name = composite_string_all_unspecified_non_empty_literals,
    code = indoc! {r#"
            <?php

            /**
             * @param literal-string $s1
             * @param literal-string $s2
             * @return non-empty-literal-string
             */
            function combine_literals(string $s1, string $s2): string {
                return "$s1-$s2";
            }
        "#}
}

test_analysis! {
    name = composite_string_union_of_different_literals,
    code = indoc! {r#"
            <?php

            /**
             * @param 'red'|'v' $c
             * @return 'hist8_red'|'hist8_v'
             */
            function build_key(string $c): string {
                return "hist8_{$c}";
            }
        "#}
}
