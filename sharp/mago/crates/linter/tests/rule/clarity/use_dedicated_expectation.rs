use indoc::indoc;
use mago_linter::rule::UseDedicatedExpectationRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    // Success cases
    test_lint_success! {
        name = dedicated_matchers,
        rule = UseDedicatedExpectationRule,
        code = indoc! {r#"
            <?php

            expect($value)->toBeArray();
            expect($value)->toBeString();
            expect($value)->toBeInt();
            expect($string)->toStartWith('prefix');
            expect($string)->toEndWith('suffix');
            expect($array)->toContain($item);
            expect($array)->toHaveKey('key');
            expect($path)->toBeFile();
            expect($path)->toBeDirectory();
            expect($obj)->toHaveProperty('name');
        "#}
    }

    test_lint_success! {
        name = non_matching_function_calls,
        rule = UseDedicatedExpectationRule,
        code = indoc! {r#"
            <?php

            expect(strlen($s) > 0)->toBeTrue();
            expect(custom_check($x))->toBeTrue();
            expect(count($array) > 0)->toBeTrue();
        "#}
    }

    // Type checking functions
    test_lint_failure! {
        name = is_array_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_array($value))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_string_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_string($value))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_int_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_int($value))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_integer_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_integer($value))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_null_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_null($value))->toBeTrue();
        "#}
    }

    // String functions
    test_lint_failure! {
        name = str_starts_with_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(str_starts_with($string, 'prefix'))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = str_ends_with_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(str_ends_with($string, 'suffix'))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = ctype_alpha_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(ctype_alpha($string))->toBeTrue();
        "#}
    }

    // Array functions
    test_lint_failure! {
        name = in_array_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(in_array($item, $array))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = array_key_exists_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(array_key_exists('key', $array))->toBeTrue();
        "#}
    }

    // File functions
    test_lint_failure! {
        name = is_file_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_file($path))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_dir_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_dir($path))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = is_readable_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_readable($path))->toBeTrue();
        "#}
    }

    test_lint_failure! {
        name = file_exists_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(file_exists($path))->toBeTrue();
        "#}
    }

    // Object functions
    test_lint_failure! {
        name = property_exists_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(property_exists($obj, 'name'))->toBeTrue();
        "#}
    }

    // Case insensitivity
    test_lint_failure! {
        name = case_insensitive_to_be_true,
        rule = UseDedicatedExpectationRule,
        count = 1,
        code = indoc! {r#"
            <?php

            expect(is_array($value))->TOBETRUE();
        "#}
    }

    // Multiple violations
    test_lint_failure! {
        name = multiple_violations,
        rule = UseDedicatedExpectationRule,
        count = 5,
        code = indoc! {r#"
            <?php

            expect(is_array($a))->toBeTrue();
            expect(is_string($b))->toBeTrue();
            expect(str_starts_with($c, 'x'))->toBeTrue();
            expect(in_array($d, $arr))->toBeTrue();
            expect(is_file($e))->toBeTrue();
        "#}
    }
