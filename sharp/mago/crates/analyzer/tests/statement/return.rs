use indoc::indoc;

use crate::test_analysis;
use mago_analyzer::code::IssueCode;

test_analysis! {
    name = empty_return_from_generator,
    code = indoc! {"
            <?php

            /**
             * @param array<string, string> $array
             * @return iterable<string>
             */
            function generator(array $array): iterable
            {
                yield $array['key'] ?? 'default';
                return;
            }
        "}
}

test_analysis! {
    name = hidden_return_from_generator,
    code = indoc! {"
            <?php

            /**
             * @param array<string, string> $array
             * @return iterable<string>
             */
            function generator(array $array): iterable
            {
                yield $array['key'] ?? 'default';

                return 123;
            }
        "},
    issues = [
        IssueCode::HiddenGeneratorReturn,
    ]
}

test_analysis! {
    name = return_from_generator,
    code = indoc! {"
            <?php

            /**
             * @template K
             * @template V
             */
            interface Traversable {}

            /**
             * stub for `Generator`
             *
             * @template K
             * @template V
             * @template S
             * @template R
             *
             * @implements Traversable<K, V>
             */
            class Generator implements Traversable {}

            /**
             * @param array<non-empty-string, non-empty-string> $array
             * @return Generator<'k', non-empty-string, void, 'final value'>
             */
            function generator(array $array): iterable
            {
                yield 'k' => $array['key'] ?? 'default';

                return 'final value';
            }
        "},
    issues = [
        // Traversable: K and V not used in interface body
        IssueCode::UnusedTemplateParameter,
        IssueCode::UnusedTemplateParameter,
        // Generator: S and R not used
        IssueCode::UnusedTemplateParameter,
        IssueCode::UnusedTemplateParameter,
    ]
}

test_analysis! {
    name = invalid_return_from_generator,
    code = indoc! {"
            <?php

            /**
             * stub for `Generator`
             *
             * @template TKey
             * @template TValue
             * @template TSend
             * @template TReturn
             */
            class Generator {}

            /**
             * @param array<non-empty-string, non-empty-string> $array
             * @return Generator<'k', non-empty-string, void, 'final value'>
             */
            function generator(array $array): iterable
            {
                yield 'k' => $array['key'] ?? 'default';

                return 'final value 2';
            }
        "},
    issues = [
        IssueCode::InvalidReturnStatement,
        // Generator stub: all 4 template params unused
        IssueCode::UnusedTemplateParameter,
        IssueCode::UnusedTemplateParameter,
        IssueCode::UnusedTemplateParameter,
        IssueCode::UnusedTemplateParameter,
    ]
}

test_analysis! {
    name = key_of_and_value_of,
    code = indoc! {"
            <?php

            class A
            {
                /**
                 * @var array<1|2|3, 'a'|'b'|'c'>
                 */
                public const FOO = [1 => 'a', 2 => 'b', 3 => 'c'];
            }

            /**
             * @return value-of<A::FOO>
             */
            function get_val(): string
            {
                return A::FOO[1];
            }

            /**
             * @return key-of<A::FOO>
             */
            function get_k(): int
            {
                return 1;
            }

            /**
             * @return list<list{key-of<A::FOO>, value-of<A::FOO>}>
             */
            function get_list(): array
            {
                return [
                    [1, 'a'],
                    [2, 'b'],
                    [3, 'c'],
                ];
            }

            /**
             * @return key-of<A::FOO>[]
             */
            function get_all_keys(): array
            {
                return [1, 2, 3];
            }

            /**
             * @return key-of<list<int>|array{a: int, b: int}>
             */
            function get_list_or_array_key(bool $as_int)
            {
                if ($as_int) {
                    return 42;
                }

                return 'a';
            }

            /**
             * @template T of array
             *
             * @param T $array
             *
             * @return key-of<T>|null
             */
            function get_a_key($array)
            {
                foreach ($array as $key => $_) {
                    return $key;
                }

                return null;
            }
        "},
}

test_analysis! {
    name = return_no_value_from_untyped_functions,
    code = indoc! {"
            <?php

            function foo() {
                return;
            }
        "},
}

test_analysis! {
    name = return_class_string_array,
    code = indoc! {"
            <?php

            class A {}
            class B extends A {}

            /**
             * @return array<class-string<A>, class-string<A>>
             */
            function example(): array {


                return [
                    A::class => B::class,
                ];
            }
        "},
}

test_analysis! {
    name = return_no_value_from_typed_void_functions,
    code = indoc! {"
            <?php

            function foo(): void {
                return;
            }
        "},
}

test_analysis! {
    name = return_no_value_from_mixed_docblock_typed_functions,
    code = indoc! {"
            <?php

            /**
             * @return mixed
             */
            function foo() {
                return;
            }
        "},
}

test_analysis! {
    name = return_no_value_from_null_docblock_typed_functions,
    code = indoc! {"
            <?php

            /**
             * @return null
             */
            function foo() {
                return;
            }
        "},
}

test_analysis! {
    name = return_no_value_from_nullable_docblock_typed_functions,
    code = indoc! {r#"
            <?php

            /**
             * @return null|string
             */
            function foo() {
                if (foo() === "a") {
                    return;
                }

                return "a";
            }
        "#},
}

test_analysis! {
    name = expanding_this,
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
                 * @return Map<Tk, Tv>
                 */
                public function toStatic(): static {
                    return $this;
                }
            }
        "},
}

test_analysis! {
    name = complex_type_return,
    code = indoc! {"
            <?php

            interface Foo {}

            interface Bar {}

            class Baz implements Foo, Bar {}

            class BarImpl implements Bar {}

            function get_bool(): bool {
                return false;
            }

            /**
             * @return string[][]|int|(Foo&Bar)|Bar[]|list{Bar, list<string>}
             */
            function foo(): mixed {
                if (get_bool()) {
                    return 42; // int
                }

                if (get_bool()) {
                    return new Baz(); // Foo&Bar
                }

                if (get_bool()) {
                    return [new BarImpl(), ['f']]; // list{Bar, list<string>}
                }

                if (get_bool()) {
                    return [new BarImpl()]; // Bar[]
                }

                return [
                    ['a', 'b', 'c'],
                    ['a', 'b', 'c'],
                    ['a', 'b', 'c'],
                    ['a', 'b', 'c'],
                ]; // string[][]
            }
        "},
}

test_analysis! {
    name = ignore_falsable_return,
    code = indoc! {"
            <?php

            /** @ignore-falsable-return */
            function get_foo(): string|false
            {
                return 'foo';
            }

            function get_bar(): string
            {
                return get_foo();
            }

            function get_baz(): string
            {
                return get_foo() ?: 'baz';
            }
        "},
}

test_analysis! {
    name = ignore_nullable_return,
    code = indoc! {"
            <?php

            /** @ignore-nullable-return */
            function get_foo(): string|null
            {
                return 'foo';
            }

            function get_bar(): string
            {
                return get_foo();
            }

            function get_baz(): string
            {
                return get_foo() ?? 'baz';
            }
        "},
}

test_analysis! {
    name = resolve_nested_generics_through_inheritance,
    code = indoc! {"
            <?php

            declare(strict_types=1);

            /**
             * @template T
             */
            interface TypeInterface
            {
                /**
                 * @assert-if-true T $value
                 */
                public function matches(mixed $value): bool;
            }

            /**
             * @template R
             * @template L
             *
             * @implements TypeInterface<L|R>
             */
            readonly class UnionType implements TypeInterface
            {
                /**
                 * @param TypeInterface<L> $left
                 * @param TypeInterface<R> $right
                 *
                 * @mutation-free
                 */
                public function __construct(
                    private TypeInterface $left,
                    private TypeInterface $right,
                ) {}

                /**
                 * @assert-if-true R|L $value
                 */
                public function matches(mixed $value): bool
                {
                    return $this->left->matches($value) || $this->right->matches($value);
                }
            }

            /**
             * @implements TypeInterface<string>
             */
            final readonly class StringType implements TypeInterface
            {
                /**
                 * @assert-if-true string $value
                 */
                public function matches(mixed $value): bool
                {
                    return $this->matches($value);
                }
            }

            /**
             * @implements TypeInterface<bool>
             */
            final readonly class BoolType implements TypeInterface
            {
                /**
                 * @assert-if-true bool $value
                 */
                public function matches(mixed $value): bool
                {
                    return $this->matches($value);
                }
            }

            /**
             * @implements TypeInterface<int>
             */
            final readonly class IntType implements TypeInterface
            {
                /**
                 * @assert-if-true int $value
                 */
                public function matches(mixed $value): bool
                {
                    return $this->matches($value);
                }
            }

            /**
             * @implements TypeInterface<float>
             */
            final readonly class FloatType implements TypeInterface
            {
                /**
                 * @assert-if-true float $value
                 */
                public function matches(mixed $value): bool
                {
                    return $this->matches($value);
                }
            }

            /**
             * @extends UnionType<string|bool, int|float>
             *
             * @internal
             */
            final readonly class ScalarType extends UnionType
            {
                /**
                 * @mutation-free
                 */
                public function __construct()
                {
                    parent::__construct(
                        new UnionType(new IntType(), new FloatType()),
                        new UnionType(new StringType(), new BoolType()),
                    );
                }
            }

            /**
             * @return TypeInterface<string|bool|int|float>
             */
            function scalar_type(): TypeInterface
            {
                return new ScalarType();
            }
        "},
    issues = [
        // TypeInterface: T is only used in @assert annotation, not in property/param/return
        IssueCode::UnusedTemplateParameter,
    ]
}
