use indoc::indoc;
use mago_linter::rule::RedundantStaticRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = reports_all_static_references_in_final_class,
        rule = RedundantStaticRule,
        count = 7,
        code = indoc! {r"
            <?php

            final class Example
            {
                private static int $value = 1;
                private const int VALUE = 1;

                public static function create(): static
                {
                    static::call();
                    $callable = static::call(...);
                    static::$value;
                    static::VALUE;
                    static::class;

                    return new static();
                }

                private static function call(): void {}
            }
        "}
    }

    test_lint_fix! {
        name = replaces_all_static_references_with_self,
        rule = RedundantStaticRule,
        code = indoc! {r"
            <?php

            final class Example
            {
                private static int $value = 1;
                private const int VALUE = 1;

                public static function create(): static
                {
                    static::call();
                    $callable = static::call(...);
                    static::$value;
                    static::VALUE;
                    static::class;

                    return new static();
                }

                private static function call(): void {}
            }
        "},
        fixed = indoc! {r"
            <?php

            final class Example
            {
                private static int $value = 1;
                private const int VALUE = 1;

                public static function create(): self
                {
                    self::call();
                    $callable = self::call(...);
                    self::$value;
                    self::VALUE;
                    self::class;

                    return new self();
                }

                private static function call(): void {}
            }
        "}
    }

    test_lint_success! {
        name = allows_static_references_in_extensible_class,
        rule = RedundantStaticRule,
        code = indoc! {r"
            <?php

            class Example
            {
                public static function create(): static
                {
                    static::boot();

                    return new static();
                }
            }
        "}
    }

    test_lint_success! {
        name = ignores_static_modifiers_and_local_variables,
        rule = RedundantStaticRule,
        code = indoc! {r"
            <?php

            final class Example
            {
                private static int $value = 1;

                public static function run(): void
                {
                    static $calls = 0;
                    $closure = static function (): void {};
                }
            }
        "}
    }

    test_lint_success! {
        name = stops_at_nested_class_like_scope,
        rule = RedundantStaticRule,
        code = indoc! {r"
            <?php

            final class Outer
            {
                public function make(): object
                {
                    return new class {
                        public function copy(): static
                        {
                            return new static();
                        }
                    };
                }
            }
        "}
    }

    test_lint_success! {
        name = ignores_enums_traits_and_interfaces,
        rule = RedundantStaticRule,
        code = indoc! {r"
            <?php

            interface Factory
            {
                public static function create(): static;
            }

            trait Creates
            {
                public static function create(): static
                {
                    return new static();
                }
            }

            enum Status
            {
                case Ready;

                public static function current(): static
                {
                    return static::Ready;
                }
            }
        "}
    }

    #[test]
    fn is_disabled_by_default() {
        assert!(!Settings::default().rules.redundant_static.enabled);
    }
