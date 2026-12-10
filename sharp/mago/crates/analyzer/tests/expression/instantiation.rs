use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = templated_class_instantiation,
    code = indoc! {"
            <?php

            /**
             * @phpstan-template K as string|int
             * @phpstan-template V
             */
            class Collection
            {
                /**
                 * @var array<K, V>
                 */
                public $items = [];

                /**
                 * @param array<K, V> $items
                 */
                public function __construct(array $items = [])
                {
                    foreach ($items as $key => $value) {
                        $this->items[$key] = $value;
                    }
                }
            }

            /**
             * @param Collection<string, string> $collection
             *
             * @return Collection<string, string>
             */
            function i_take_string_collection(Collection $collection): Collection
            {
                return $collection;
            }

            $collection = new Collection(['name' => 'John Doe']);
            i_take_string_collection($collection); // ok

            $collection = new Collection(['age' => 30]);
            i_take_string_collection($collection); // error
        "},
    issues = [
        IssueCode::InvalidArgument, // expected Collection<string, string>, got Collection<string, int>
    ],
}

test_analysis! {
    name = ambiguous_instantiation_target,
    code = indoc! {"
            <?php

            class A {}
            class B {}
            class C {}

            /**
             * @param A|class-string<B>|class-string<C> $instance
             */
            function foo(A|string $instance): A|B|C {
                $instance = new $instance;

                return $instance;
            }
        "},
    issues = [
        IssueCode::AmbiguousInstantiationTarget, // `new $instance` could be A, B, C, or <unknown>
        IssueCode::UnsafeInstantiation, // `A` is not final
        IssueCode::UnsafeInstantiation, // `B` is not final
        IssueCode::UnsafeInstantiation, // `C` is not final
    ],
}

test_analysis! {
    name = instantiation_of_interface,
    code = indoc! {"
            <?php

            interface MyInterface {}

            $a = new MyInterface();
        "},
    issues = [
        IssueCode::InterfaceInstantiation,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_of_trait,
    code = indoc! {"
            <?php

            trait MyTrait {}

            $a = new MyTrait();
        "},
    issues = [
        IssueCode::TraitInstantiation,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_of_enum,
    code = indoc! {"
            <?php

            enum MyEnum {}

            $a = new MyEnum();
        "},
    issues = [
        IssueCode::EnumInstantiation,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_of_abstract_class,
    code = indoc! {"
            <?php

            abstract class MyAbstractClass {}

            $a = new MyAbstractClass();
        "},
    issues = [
        IssueCode::AbstractInstantiation,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_self_outside_class,
    code = indoc! {"
            <?php

            $a = new self();
        "},
    issues = [
        IssueCode::SelfOutsideClassScope,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_static_outside_class,
    code = indoc! {"
            <?php

            $a = new static();
        "},
    issues = [
        IssueCode::StaticOutsideClassScope,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_parent_outside_class,
    code = indoc! {"
            <?php

            $a = new parent();
        "},
    issues = [
        IssueCode::ParentOutsideClassScope,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_of_undefined_class,
    code = indoc! {"
            <?php

            $a = new NonExistentClass();
        "},
    issues = [
        IssueCode::NonExistentClass,
        IssueCode::ImpossibleAssignment, // $a becomes never
    ]
}

test_analysis! {
    name = instantiation_from_invalid_expression_type,
    code = indoc! {"
            <?php

            $className = 123; // Not a class string

            $a = new $className();
        "},
    issues = [
        IssueCode::InvalidClassStringExpression,
        IssueCode::ImpossibleAssignment, // `$a` becomes never
    ]
}

test_analysis! {
    name = instantiation_from_general_string_variable,
    code = indoc! {"
            <?php

            /** @param string $className */
            function create_instance(string $className) {
                return new $className();
            }
        "},
    issues = [
        IssueCode::UnknownClassInstantiation, // `new $className()` could be any object
    ]
}

test_analysis! {
    name = instantiation_from_mixed_variable,
    code = indoc! {"
            <?php
            /** @param mixed $className */
            function create_instance_mixed($className) {
                return new $className();
            }
        "},
    issues = [
        IssueCode::UnknownClassInstantiation, // `new $className()` could be any object
    ]
}

test_analysis! {
    name = instantiation_too_many_args_no_constructor,
    code = indoc! {"
            <?php
            class NoConstructor {}
            $a = new NoConstructor(1, 2, 3);
        "},
    issues = [IssueCode::TooManyArguments]
}

test_analysis! {
    name = instantiation_too_many_args_with_constructor,
    code = indoc! {"
            <?php
            class WithConstructor {
                public function __construct(int $a, int $b) {}
            }
            $a = new WithConstructor(1, 2, 3);
        "},
    issues = [IssueCode::TooManyArguments]
}

test_analysis! {
    name = instantiation_with_child_constructor,
    code = indoc! {"
            <?php

            class Base {
                public function __construct(int $a) {}
            }

            class Child extends Base {
                public function __construct(string $b) {}
            }

            $a = new Child(1);
        "},
    issues = [
        IssueCode::InvalidArgument,
    ]
}

test_analysis! {
    name = instantiation_with_parent_constructor,
    code = indoc! {"
            <?php

            class Base {
                public function __construct(int $a) {}
            }

            final class Child extends Base {
            }

            $a = new Child(1);
        "}
}

test_analysis! {
    name = resolve_nested_type_parameters,
    code = indoc! {"
            <?php

            /**
             * @template-covariant T
             */
            final readonly class Box
            {
                /**
                 * @param T $value
                 */
                public function __construct(
                    private mixed $value,
                ) {}

                /**
                 * @return T
                 */
                public function get(): mixed {
                    return $this->value;
                }
            }

            /**
             * @return Box<Box<Box<42>>>
             */
            function get_box_of_box_of_box(): Box {
                return new Box(new Box(new Box(42)));
            }
        "},
}

test_analysis! {
    name = handles_recursive_type,
    code = indoc! {"
            <?php

            /** @template T */
            final readonly class Example {
                /** @return Example<Example<T>> */
                public function return_something(): Example {
                    /** @var Example<Example<T>> */
                    return new Example();
                }
            }
        "},
}

test_analysis! {
    name = self_is_static_in_final_class,
    code = indoc! {"
            <?php

            /**
             * @template Tk of array-key
             * @template Tv
             */
            final class Map {
                /**
                 * @var array<Tk, Tv> $elements
                 */
                private array $elements;

                /**
                 * @param array<Tk, Tv> $elements
                 */
                public function __construct(array $elements = []) {
                    $this->elements = $elements;
                }

                /** @return array<Tk, Tv> */
                public function getElements(): array { return $this->elements; }

                /**
                 * @return static
                 */
                public static function getStatic(): static {
                    return new self(); // `self` is same as `static` since the class is final
                }
            }
        "},
}
