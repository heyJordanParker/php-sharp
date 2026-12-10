use indoc::indoc;
use mago_linter::rule::MissingDocsConfig;
use mago_linter::rule::MissingDocsRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

fn reset(config: &mut MissingDocsConfig) {
    config.functions = false;
    config.classes = false;
    config.interfaces = false;
    config.traits = false;
    config.enums = false;
    config.enum_cases = false;
    config.constants = false;
    config.statics = false;
    config.methods = false;
    config.properties = false;
}

    test_lint_failure! {
        name = function_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
        },
        code = indoc! {r#"
            <?php

            function identity(string $value): string {
                return $value;
            }
        "#}
    }

    test_lint_success! {
        name = function_with_docblock,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
        },
        code = indoc! {r#"
            <?php

            /**
             * This function returns the input unchanged.
             */
            function identity(string $value): string {
                return $value;
            }
        "#}
    }

    test_lint_success! {
        name = function_without_docblock_but_lint_disabled_for_functions,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.methods = true;
        },
        code = indoc! {r#"
            <?php

            function foo(string $value): void {
            }
        "#}
    }

    test_lint_failure! {
        name = namespace_function_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
        },
        code = indoc! {r#"
            <?php

            namespace App;

            function foo(): void {
            }
        "#}
    }

    test_lint_failure! {
        name = class_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.classes = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
            }
        "#}
    }

    test_lint_success! {
        name = class_with_docblock,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.classes = true;
        },
        code = indoc! {r#"
            <?php

            /**
             * Represents a foo.
             */
            class Foo {
            }
        "#}
    }

    test_lint_failure! {
        name = interface_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.interfaces = true;
        },
        code = indoc! {r#"
            <?php

            interface Foo {
            }
        "#}
    }

    test_lint_failure! {
        name = trait_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.traits = true;
        },
        code = indoc! {r#"
            <?php

            trait LogsMessages {
            }
        "#}
    }

    test_lint_failure! {
        name = enum_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.enums = true;
        },
        code = indoc! {r#"
            <?php

            enum Status {
                case Open;
            }
        "#}
    }

    test_lint_failure! {
        name = enum_without_docblock_on_cases_or_methods,
        rule = MissingDocsRule,
        count = 3,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.enum_cases = true;
            s.rules.missing_docs.config.methods = true;
        },
        code = indoc! {r#"
            <?php

            enum Foo {
                case Bar;
                case Baz;

                public function toString(): string {
                    return $this->name;
                }
            }
        "#}
    }

    test_lint_success! {
        name = enum_with_docblock_on_cases_and_methods,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.enum_cases = true;
            s.rules.missing_docs.config.methods = true;
        },
        code = indoc! {r#"
            <?php

            enum Foo {
                /**
                 * Bar case docs.
                 */
                case Bar;

                /**
                 * Baz case docs.
                 */
                case Baz;

                /**
                 * Returns the string representation.
                 */
                public function toString(): string {
                    return $this->name;
                }
            }
        "#}
    }

    test_lint_failure! {
        name = top_level_constant_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.constants = true;
        },
        code = indoc! {r#"
            <?php

            const FOO = 'bar';
        "#}
    }

    test_lint_failure! {
        name = class_constant_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.constants = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public const BAR = 'baz';
            }
        "#}
    }

    test_lint_success! {
        name = class_constant_without_docblock_but_constant_lint_disabled,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.methods = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public const BAR = 'baz';
            }
        "#}
    }

    test_lint_failure! {
        name = static_variable_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.statics = true;
        },
        code = indoc! {r#"
            <?php

            static $foo = 'bar';
        "#}
    }

    test_lint_failure! {
        name = method_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.methods = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                }
            }
        "#}
    }

    test_lint_success! {
        name = method_without_docblock_but_method_lint_disabled,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.properties = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function bar(): void {
                }
            }
        "#}
    }

    test_lint_failure! {
        name = property_without_docblock,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.properties = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public string $bar;
            }
        "#}
    }

    test_lint_success! {
        name = property_with_docblock,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.properties = true;
        },
        code = indoc! {r#"
            <?php

            class Foo {
                /**
                 * The bar value.
                 */
                public string $bar;
            }
        "#}
    }

    test_lint_success! {
        name = excluded_function_by_prefix,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
            s.rules.missing_docs.config.exclusions.functions = vec!["^test_".to_string(), "^get[A-Z]".to_string()];
        },
        code = indoc! {r#"
            <?php

            function test_it_works(): void {
            }

            function getName(): string {
                return 'x';
            }
        "#}
    }

    test_lint_failure! {
        name = non_excluded_function_still_reported,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
            s.rules.missing_docs.config.exclusions.functions = vec!["^test_".to_string()];
        },
        code = indoc! {r#"
            <?php

            function compute(): void {
            }
        "#}
    }

    test_lint_success! {
        name = excluded_method_by_accessor_prefix,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.methods = true;
            s.rules.missing_docs.config.exclusions.methods = vec!["^get[A-Z]".to_string(), "^set[A-Z]".to_string()];
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public function getName(): string {
                    return 'x';
                }

                public function setName(string $name): void {
                }
            }
        "#}
    }

    test_lint_success! {
        name = excluded_class_by_suffix,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.classes = true;
            s.rules.missing_docs.config.exclusions.classes = vec!["Test$".to_string()];
        },
        code = indoc! {r#"
            <?php

            class FooTest {
            }
        "#}
    }

    test_lint_success! {
        name = excluded_property_matches_bare_name,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.properties = true;
            s.rules.missing_docs.config.exclusions.properties = vec!["^cached".to_string()];
        },
        code = indoc! {r#"
            <?php

            class Foo {
                public string $cachedValue;
            }
        "#}
    }

    test_lint_success! {
        name = excluded_multi_name_constant_all_match,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.constants = true;
            s.rules.missing_docs.config.exclusions.constants = vec!["^INTERNAL_".to_string()];
        },
        code = indoc! {r#"
            <?php

            const INTERNAL_A = 1, INTERNAL_B = 2;
        "#}
    }

    test_lint_failure! {
        name = multi_name_constant_partial_match_still_reported,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.constants = true;
            s.rules.missing_docs.config.exclusions.constants = vec!["^INTERNAL_".to_string()];
        },
        code = indoc! {r#"
            <?php

            const INTERNAL_A = 1, PUBLIC_B = 2;
        "#}
    }

    test_lint_failure! {
        name = invalid_exclude_pattern_is_ignored,
        rule = MissingDocsRule,
        count = 1,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
            s.rules.missing_docs.config.exclusions.functions = vec!["(unclosed".to_string()];
        },
        code = indoc! {r#"
            <?php

            function compute(): void {
            }
        "#}
    }

    test_lint_failure! {
        name = non_docblock_comment_does_not_satisfy_rule,
        rule = MissingDocsRule,
        settings = |s: &mut Settings| {
            reset(&mut s.rules.missing_docs.config);
            s.rules.missing_docs.config.functions = true;
        },
        code = indoc! {r#"
            <?php

            // This is just a normal comment.
            function foo(): void {
            }
        "#}
    }
