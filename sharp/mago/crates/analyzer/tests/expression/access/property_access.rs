use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = accessing_generic_property,
    code = indoc! {"
            <?php

            /**
             * @template K
             * @template V
             */
            class Collection
            {
                /**
                 * @var array<K, V>
                 */
                public $items = [];
            }

            /**
             * @param Collection<int, non-empty-string> $collection
             *
             * @return null|non-empty-string
             */
            function read_entries(Collection $collection, int $key): null|string {
                return $collection->items[$key] ?? null;
            }
        "}
}

test_analysis! {
    name = accessing_string_enum_properties,
    code = indoc! {"
            <?php

            enum Color: string {
                case Red = 'red';
                case Green = 'green';
                case Blue = 'blue';
            }

            /**
             * @return 'Red'|'Green'|'Blue'
             */
            function get_color_name(Color $color): string {
                return $color->name;
            }

            /**
             * @return 'red'|'green'|'blue'
             */
            function get_color_value(Color $color): string {
                return $color->value;
            }

            /**
             * @return 'Red'
             */
            function get_specific_case_name(): string {
                return Color::Red->name;
            }

            /**
             * @return 'red'
             */
            function get_specific_case_value(): string {
                return Color::Red->value;
            }
        "}
}

test_analysis! {
    name = accessing_int_enum_properties,
    code = indoc! {"
            <?php

            enum Color: int {
                case Red = 0;
                case Green = 1;
                case Blue = 2;
            }

            /**
             * @return 'Red'|'Green'|'Blue'
             */
            function get_color_name(Color $color): string {
                return $color->name;
            }

            /**
             * @return 0|1|2
             */
            function get_color_value(Color $color): int {
                return $color->value;
            }

            /**
             * @return 'Red'
             */
            function get_specific_case_name(): string {
                return Color::Red->name;
            }

            /**
             * @return 0
             */
            function get_specific_case_value(): int {
                return Color::Red->value;
            }
        "}
}

test_analysis! {
    name = accessing_enum_properties,
    code = indoc! {"
            <?php

            enum Color {
                case Red;
                case Green;
                case Blue;
            }

            /**
             * @return 'Red'|'Green'|'Blue'
             */
            function get_color_name(Color $color): string {
                return $color->name;
            }

            /**
             * @return 'Red'
             */
            function get_specific_case_name(): string {
                return Color::Red->name;
            }
        "}
}

test_analysis! {
    name = redundant_nullsafe_property_access,
    code = indoc! {"
            <?php

            class Foo {
                public string $bar = '';
            }

            function test(Foo $foo): void {
                echo $foo?->bar;
            }
        "},
    issues = [
        IssueCode::RedundantNullsafeOperator,
    ]
}

test_analysis! {
    name = accessing_property_on_null,
    code = indoc! {"
            <?php

            class Foo {
                public string $bar = '';
            }

            function test(?Foo $foo): void {
                echo $foo->bar;
            }
        "},
    issues = [
        IssueCode::PossiblyNullPropertyAccess,
    ]
}

test_analysis! {
    name = accessing_property_on_null_inside_coalescing,
    code = indoc! {"
            <?php

            class Foo {
                public string $bar = '';
            }

            function test(?Foo $foo): void {
                $bar = $foo->bar ?? 'default';

                echo $bar;
            }
        "},
}

test_analysis! {
    name = accessing_property_on_null_inside_isset,
    code = indoc! {r#"
            <?php

            class Foo {
                public string $bar = '';
            }

            function test(?Foo $foo): void {
                if (isset($foo->bar)) {
                    echo "Property exists";
                }
            }
        "#},
}

test_analysis! {
    name = accessing_property_on_nullsafe,
    code = indoc! {"
            <?php

            class Foo {
                public string $bar = '';
            }

            function test(?Foo $foo): void {
                echo $foo?->bar;
            }
        "},
    issues = []
}

test_analysis! {
    name = accessing_property_on_mixed,
    code = indoc! {"
            <?php

            function test(mixed $value): void {
                echo $value->bar;
            }
        "},
    issues = [
        IssueCode::MixedPropertyAccess,
        IssueCode::MixedArgument,
    ]
}

test_analysis! {
    name = accessing_property_on_non_object,
    code = indoc! {"
            <?php

            function test(int $value): void {
                echo $value->bar;
            }
        "},
    issues = [
        IssueCode::InvalidPropertyAccess,
    ]
}

test_analysis! {
    name = accessing_non_existent_property,
    code = indoc! {"
            <?php

            class Foo {
                public string $bar = '';
            }

            function i_take_null(null $_): void {}

            function test(Foo $foo): void {
                i_take_null($foo->baz);
            }
        "},
    issues = [
        IssueCode::NonExistentProperty,
        IssueCode::MixedArgument,
    ]
}

test_analysis! {
    name = accessing_property_on_generic_object,
    code = indoc! {"
            <?php

            /**
             * @template T
             */
            class GenericClass {
                /**
                 * @var T
                 */
                public $value;
            }

            /**
             * @param GenericClass<int> $generic
             *
             * @return int
             */
            function test(GenericClass $generic): int {
                return $generic->value;
            }
        "}
}

test_analysis! {
    name = property_access_definite_null_error,
    code = indoc! {"
            <?php

            function test(): null {
                $obj = null;
                $value = $obj->property;
                return $value;
            }
        "},
    issues = [
        IssueCode::NullPropertyAccess,
    ]
}

test_analysis! {
    name = property_access_dynamic_name_unknown_type,
    code = indoc! {r#"
            <?php

            class Foo { public string $known = "val"; }

            function test(): string {
                $obj = new Foo();
                return $obj->{$propName};
             }
        "#},
    issues = [
        IssueCode::UndefinedVariable,
        IssueCode::InvalidMemberSelector,
        IssueCode::MixedReturnStatement,
    ]
}

test_analysis! {
    name = property_access_dynamic_name_literal_string,
    code = indoc! {r#"
            <?php
            class Foo { public string $known = "val"; }

            function test(): string {
                $obj = new Foo();
                $propName = "k" . "nown";
                return $obj->{$propName};
            }
        "#},
}

test_analysis! {
    name = property_access_dynamic_numeric_name,
    code = indoc! {r#"
            <?php

            class Foo { public string $known = "val"; }

            function test(): string {
                $obj = new Foo();
                $propName = 123;
                return $obj->{$propName};
            }
        "#},
    issues = [
        IssueCode::NonExistentProperty,
        IssueCode::MixedReturnStatement,
    ]
}

test_analysis! {
    name = property_access_on_generic_object_type_error,
    code = indoc! {"
            <?php

            function get_prop(object $obj): mixed {
                return $obj->some_property;
            }
        "},
    issues = [IssueCode::AmbiguousObjectPropertyAccess]
}

test_analysis! {
    name = property_access_nullsafe_on_nullable_union_valid,
    code = indoc! {r#"
            <?php
            class Bar { public string $prop = "value"; }

            function get_prop_safe(Bar|null $obj): ?string {
                return $obj?->prop;
            }
        "#},
}

test_analysis! {
    name = property_access_on_interface_variable,
    code = indoc! {"
            <?php

            interface MyInterface {}

            function get_prop_from_interface(MyInterface $iface): null {
                return $iface->some_prop;
            }
        "},
    issues = [
        IssueCode::NonExistentProperty,
        IssueCode::MixedReturnStatement,
    ]
}

test_analysis! {
    name = property_access_on_enum_variable,
    code = indoc! {"
            <?php

            enum X {}

            function get_prop_from_enum(X $x): null {
                return $x->some_prop;
            }
        "},
    issues = [
        IssueCode::NonExistentProperty,
    ]
}

test_analysis! {
    name = property_access_on_final_class_variable,
    code = indoc! {"
            <?php

            final class X {}

            function get_prop_from_final_class(X $x): null {
                return $x->some_prop;
            }
        "},
    issues = [
        IssueCode::NonExistentProperty,
    ]
}

test_analysis! {
    name = property_access_chain_intermediate_possibly_null,
    code = indoc! {r#"
            <?php

            class A { public ?B $b_prop = null; }
            class B { public string $c_prop = "value"; }

            function get_nested(A $a): ?string {
                return $a->b_prop->c_prop;
            }
        "#},
    issues = [
        IssueCode::PossiblyNullPropertyAccess
    ]
}

test_analysis! {
    name = property_access_chain_nullsafe_intermediate,
    code = indoc! {r#"
            <?php

            class A { public ?B $b_prop = null; }
            class B { public string $c_prop = "value"; }

            function get_nested_safe(A $a): ?string {
                return $a->b_prop?->c_prop;
            }
        "#},
}

test_analysis! {
    name = property_access_on_void_function_result,
    code = indoc! {"
            <?php

            function returns_void(): void {}

            $result = returns_void();
            echo $result->property;
        "},
    issues = [
        IssueCode::NullPropertyAccess,
    ]
}

test_analysis! {
    name = property_access_multiple_selectors,
    code = indoc! {"
            <?php

            class a
            {
                public string $x = '';
                public bool $y = false;
            }

            class b
            {
                public int $x = 1;
                public float $y = 1.2;
            }

            /**
             * @template T of scalar
             */
            class c
            {
                /**
                 * @var list<T>
                 */
                public array $x = [];

                public false $y = false;
            }

            /**
             * @param a|b|c<int> $o
             * @param 'x'|'y' $p
             * @return bool|float|string|int|list<int>
             */
            function get(a|b|c $o, string $p): bool|float|string|int|array
            {
                return $o->{$p};
            }
        "},
}

test_analysis! {
    name = accessing_non_existent_class_property,
    code = indoc! {"
            <?php

            function example($class): void {
                if ($class instanceof NonExistingClass) {
                    $class->bar;
                }
            }
        "},
    issues = [
        IssueCode::NonExistentClassLike,
        IssueCode::NonExistentClassLike,
        IssueCode::UnusedStatement,
    ]
}

test_analysis! {
    name = trait_property_access,
    code = indoc! {r#"
            <?php

            trait A {
                private string $x = "hello 1";
                protected string $y = "hello 2";
            }

            class B {
                use A;

                public function c(): void {
                    echo $this->x; // private property access
                    echo $this->y; // protected property access
                }
            }

            new B()->c();
        "#},
}
