use indoc::indoc;
use mago_linter::rule::NoRedundantYieldFromRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = direct_yield_is_fine,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield 1;
                yield 'key' => 2;
            }
        "}
    }

    test_lint_success! {
        name = yield_from_multi_element_array_is_fine,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [1, 2, 3];
                yield from array(4, 5, 6);
            }
        "}
    }

    test_lint_success! {
        name = yield_from_variable_is_fine,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen($iterator) {
                yield from $iterator;
            }
        "}
    }

    test_lint_success! {
        name = yield_from_function_call_is_fine,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from getItems();
            }
        "}
    }

    test_lint_success! {
        name = yield_from_empty_array_is_fine,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [];
                yield from array();
            }
        "}
    }

    // Failure cases - SHOULD produce lint issues

    test_lint_failure! {
        name = yield_from_single_value_array,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [1];
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_value_legacy_array,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from array(1);
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_keyed_array,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from ['foo' => 'bar'];
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_keyed_legacy_array,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from array('foo' => 'bar');
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_complex_value,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [new stdClass()];
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_keyed_complex_value,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from ['key' => new stdClass()];
            }
        "}
    }

    test_lint_failure! {
        name = multiple_single_element_yield_from,
        rule = NoRedundantYieldFromRule,
        count = 3,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [1];
                yield from array(2);
                yield from ['key' => 3];
            }
        "}
    }

    test_lint_failure! {
        name = yield_from_single_numeric_key,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [0 => 'value'];
            }
        "}
    }

    test_lint_fix! {
        name = fix_yield_from_single_value_with_trailing_comma,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [
                    'a',
                ];
            }
        "},
        fixed = indoc! {r"
            <?php

            function gen() {
                yield 'a';
            }
        "}
    }

    test_lint_fix! {
        name = fix_yield_from_single_value_no_trailing_comma,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from [1];
            }
        "},
        fixed = indoc! {r"
            <?php

            function gen() {
                yield 1;
            }
        "}
    }

    test_lint_fix! {
        name = fix_yield_from_single_value_legacy_array_with_trailing_comma,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from array(
                    'a',
                );
            }
        "},
        fixed = indoc! {r"
            <?php

            function gen() {
                yield 'a';
            }
        "}
    }

    test_lint_fix! {
        name = fix_yield_from_keyed_single_element,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            function gen() {
                yield from ['foo' => 'bar'];
            }
        "},
        fixed = indoc! {r"
            <?php

            function gen() {
                yield 'foo' => 'bar';
            }
        "}
    }

    test_lint_fix! {
        name = fix_issue_1797_repro,
        rule = NoRedundantYieldFromRule,
        code = indoc! {r"
            <?php

            declare(strict_types=1);

            class Trigger
            {
                public static function trailingComma(): iterable
                {
                    yield from [
                        'a',
                    ];
                }

                public static function noTrailingComma(): iterable
                {
                    yield from [
                        'b'
                    ];
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            declare(strict_types=1);

            class Trigger
            {
                public static function trailingComma(): iterable
                {
                    yield 'a';
                }

                public static function noTrailingComma(): iterable
                {
                    yield 'b';
                }
            }
        "}
    }
