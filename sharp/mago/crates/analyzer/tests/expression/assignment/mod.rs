mod property_assignment;
mod static_property_assignment;

use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;
use mago_analyzer::settings::Settings;

test_analysis! {
    name = test_var_docblock,
    code = indoc! {"
            <?php

            namespace Example;

            /**
             * @template T
             */
            class Suspension
            {
                /**
                 * @template S
                 *
                 * @return Suspension<S>
                 */
                public static function create(): Suspension
                {
                    return new self();
                }

                /**
                 * @param T $_value
                 */
                public function resume(mixed $_value): void
                {
                    exit(0);
                }

                /**
                 * @return T
                 *
                 * @psalm-suppress InvalidReturnType
                 */
                public function suspend(): mixed
                {
                    exit(0);
                }
            }

            /** @var Suspension<string> */
            $suspension = Suspension::create();
            $suspension->resume('Hello, World!');
            $value = $suspension->suspend();

            echo $value;
        "}
}

test_analysis! {
    name = test_var_docblock_override_narrow,
    code = indoc! {"
            <?php

            namespace Example;

            /**
             * @return scalar
             */
            function get_scalar() {
                return 'Hello, World!';
            }

            /** @var string */
            $scalar = get_scalar();
        "},
}

test_analysis! {
    name = test_var_docblock_override_widen,
    code = indoc! {"
            <?php

            /**
             * @return list<int>
             */
            function get_list(): array {
                return [1, 2, 3];
            }

            /** @var list<int|string> */
            $scalar = get_list();
        "},
}

test_analysis! {
    name = test_var_docblock_overridei,
    code = indoc! {"
            <?php

            /**
             * @return list<int>
             */
            function get_list(): array {
                return [1, 2, 3];
            }

            /** @var bool */
            $scalar = get_list();
        "},
    issues = [
        IssueCode::DocblockTypeMismatch,
    ]
}

test_analysis! {
    name = list_assignment,
    code = indoc! {"
            <?php

            /**
             * @return array{a: int, b: int}
             */
            function get_a_and_b(): array {
                return ['a' => 1, 'b' => 2];
            }

            /**
             * @return array{1, 2}
             */
            function get_tuple(): array {
                return [1, 2];
            }

            function list_assignment(): void {
                list($_a, $_b) = get_tuple();
                list('a' => $_a, 'b' => $_b) = get_a_and_b();
            }

            function array_assignment(): void {
                [$_a, $_b] = get_tuple();
                ['a' => $_a, 'b' => $_b] = get_a_and_b();
            }
        "}
}

test_analysis! {
    name = destructuring_shape,
    code = indoc! {"
            <?php

            /**
             * @return array{name: string, age: int, hobbies: list<string>}
             */
            function get_shape(): array
            {
                return [
                    'name' => 'John Doe',
                    'age' => 30,
                    'hobbies' => ['reading', 'gaming', 'hiking'],
                ];
            }

            /**
             * @param string $_string
             */
            function i_take_string(string $_string): void {}

            /**
             * @param int $_int
             */
            function i_take_int(int $_int): void {}

            /**
             * @param list<string> $_list
             */
            function i_take_list_of_strings(array $_list): void {}

            ['name' => $name, 'age' => $age, 'hobbies' => $hobbies] = get_shape();

            i_take_string($name); // OK
            i_take_int($age); // OK
            i_take_list_of_strings($hobbies); // OK
        "},
}

test_analysis! {
    name = destructuring_keyed_shape_to_variables,
    code = indoc! {"
            <?php
            /** @return array{name: string, age: int, hobbies: list<string>} */
            function get_user_shape(): array {
                return ['name' => 'John', 'age' => 30, 'hobbies' => ['coding']];
            }
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            /** @param int $_i */
            function i_take_int(int $_i): void {}
            /** @param list<string> $_l */
            function i_take_list_of_strings(array $_l): void {}

            ['name' => $name, 'age' => $age, 'hobbies' => $hobbies] = get_user_shape();

            i_take_string($name);
            i_take_int($age);
            i_take_list_of_strings($hobbies);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_list_to_variables,
    code = indoc! {"
            <?php
            /** @return list<string> */
            function get_simple_list(): array { return ['a', 'b', 'c']; }
            /** @param string $_s */
            function i_take_string(string $_s): void {}

            [$a, $b, $c] = get_simple_list();
            i_take_string($a);
            i_take_string($b);
            i_take_string($c);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_list_with_skipped_elements,
    code = indoc! {"
            <?php
            /** @param 'one' $_s */
            function i_take_one(string $_s): void {}
            /** @param 'three' $_s */
            function i_take_three(string $_s): void {}

            [$first, , $third] = ['one', 'two', 'three'];
            i_take_one($first);

            i_take_three($third);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_list_with_trailing_comma_skip,
    code = indoc! {"
            <?php
            /** @param 10 $_i */
            function i_take_ten(int $_i): void {}
            [$x, , ] = [10, 20, 30];
            i_take_ten($x);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_nested_list_within_keyed,
    code = indoc! {"
            <?php
            /** @return array{name: string, data: list<int>} */
            function get_shape_with_list(): array { return ['name' => 'test', 'data' => [10, 20]]; }
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            /** @param int $_i */
            function i_take_int(int $_i): void {}

            ['name' => $name, 'data' => [$val1, $val2]] = get_shape_with_list();
            i_take_string($name);
            i_take_int($val1);
            i_take_int($val2);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_nested_keyed_within_list,
    code = indoc! {"
            <?php
            /** @return list<array{id: int}> */
            function get_list_of_shapes(): array { return [['id' => 1], ['id' => 2]]; }
            /** @param int $_i */
            function i_take_int(int $_i): void {}

            [['id' => $firstId], ['id' => $secondId]] = get_list_of_shapes();
            i_take_int($firstId);
            i_take_int($secondId);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_empty_array_results_in_null,
    code = indoc! {"
            <?php
            /** @param null $_n */
            function i_take_null($_n): void {}
            [$d, $e] = [];
            i_take_null($d);
            i_take_null($e);
        "},
    issues = [
        IssueCode::MismatchedArrayIndex,
        IssueCode::MismatchedArrayIndex,
    ]
}

test_analysis! {
    name = destructuring_missing_keyed_element_results_in_null,
    code = indoc! {"
            <?php
            /** @param null $_n */
            function i_take_null($_n): void {}
            /** @return array{name: string} */
            function get_partial_shape(): array { return ['name' => 'test']; }

            ['name' => $name, 'age' => $age] = get_partial_shape();
            i_take_null($age);
        "},
    issues = [
        IssueCode::UndefinedStringArrayIndex,
    ]
}

test_analysis! {
    name = destructuring_list_with_fewer_elements_results_in_null,
    code = indoc! {"
            <?php
            /** @param null $_n */
            function i_take_null($_n): void {}
            /** @param int $_i */
            function i_take_int(int $_i): void {}

            [$a, $b] = [1];
            i_take_int($a);
            i_take_null($b);
        "},
    issues = [
        IssueCode::UndefinedIntArrayIndex,
    ]
}

test_analysis! {
    name = destructuring_list_syntax_basic,
    code = indoc! {"
            <?php
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            list($a, $b) = ['A', 'B'];
            i_take_string($a);
            i_take_string($b);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_list_syntax_with_skipped_elements,
    code = indoc! {"
            <?php
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            list($a, , $c) = ['A', 'B', 'C'];
            i_take_string($a);
            i_take_string($c);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_list_syntax_with_keyed_source,
    code = indoc! {"
            <?php
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            $source = [0 => 'a', 1 => 'b', 'key' => 'c'];
            list($a, $b) = $source;
            i_take_string($a);
            i_take_string($b);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_keyed_with_integer_keys,
    code = indoc! {"
            <?php
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            $source = [1 => 'one', 2 => 'two'];
            [1 => $val1, 2 => $val2] = $source;
            i_take_string($val1);
            i_take_string($val2);
        "},
    issues = []
}

test_analysis! {
    name = destructuring_empty_target_is_valid,
    code = indoc! {"
            <?php
            [] = [1, 2, 3]; // This is valid syntax, should produce no errors.
        "},
    issues = []
}

test_analysis! {
    name = destructuring_keyed_from_list_source,
    code = indoc! {r#"
            <?php
            /** @return list<string> */
            function get_list(): array { return ["a", "b"]; }
            /** @param string $_s */
            function i_take_string(string $_s): void {}
            [0 => $valA, 1 => $valB] = get_list();
            i_take_string($valA);
            i_take_string($valB);
        "#},
    issues = []
}

test_analysis! {
    name = destructuring_list_from_typed_array,
    settings = Settings {
        allow_possibly_undefined_array_keys: false,
        ..Default::default()
    },
    code = indoc! {"
            <?php

            /** @param array<int, float> $source */
            function test_typed_source(array $source): void {
                [$a, $b] = $source;
                /** @param float $_f */
                function i_take_float(float $_f): void {}
                i_take_float($a);
                i_take_float($b);
            }
        "},
    issues = [
        IssueCode::PossiblyUndefinedIntArrayIndex,
        IssueCode::PossiblyUndefinedIntArrayIndex,
    ]
}

test_analysis! {
    name = destructuring_list_from_typed_array_with_undefined_keys,
    settings = Settings {
        allow_possibly_undefined_array_keys: true,
        ..Default::default()
    },
    code = indoc! {"
            <?php

            /** @param array<int, float> $source */
            function test_typed_source(array $source): void {
                [$a, $b] = $source;
                /** @param float $_f */
                function i_take_float(float $_f): void {}
                i_take_float($a);
                i_take_float($b);
            }
        "},
}

test_analysis! {
    name = expression_is_too_complex,
    code = indoc! {"
            <?php

            function is_special_case(int $id, int $count, float $score, float $threshold, bool $is_active, bool $is_admin, string $name, string $role, string $permission, string $category): bool {
                $result = (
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
                );

                return $result;
            }
        "},
    issues = [
        IssueCode::ExpressionIsTooComplex,
    ]
}
