use indoc::indoc;
use mago_linter::rule::PreferArraySpreadRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = spread_operator_is_fine,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = [...$first, ...$second];
        "#}
    }

    test_lint_success! {
        name = call_with_unpacked_argument_is_not_reported,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge(...$arrays);
        "#}
    }

    test_lint_failure! {
        name = multiple_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, $b, $c);
        "#}
    }

    test_lint_failure! {
        name = single_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $copied = array_merge($a);
        "#}
    }

    test_lint_failure! {
        name = no_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $empty = array_merge();
        "#}
    }

    test_lint_fix! {
        name = fix_multiple_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, $b, $c);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, ...$b, ...$c];
        "#}
    }

    test_lint_fix! {
        name = fix_single_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $copied = array_merge($a);
        "#},
        fixed = indoc! {r#"
            <?php

            $copied = [...$a];
        "#}
    }

    test_lint_fix! {
        name = fix_no_argument_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $empty = array_merge();
        "#},
        fixed = indoc! {r#"
            <?php

            $empty = [];
        "#}
    }

    test_lint_fix! {
        name = fix_array_literal_argument_is_inlined,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, [1, 2, 3]);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, 1, 2, 3];
        "#}
    }

    test_lint_fix! {
        name = fix_legacy_array_literal_is_inlined,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, array(1, 2, 3));
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, 1, 2, 3];
        "#}
    }

    test_lint_fix! {
        name = fix_array_literal_with_string_keys_is_inlined,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, ['x' => 1, 'y' => 2]);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, 'x' => 1, 'y' => 2];
        "#}
    }

    test_lint_fix! {
        name = fix_array_literals_with_integer_keys_are_spread,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $y = [7 => 'y'];

            $single = array_merge([5 => 'x']);
            $twoLiterals = array_merge([5 => 'x'], [7 => 'y']);
            $duplicateKeys = array_merge([5 => 'x'], [5 => 'y']);
            $literalThenVariable = array_merge([5 => 'x'], $y);
            $variableThenLiteral = array_merge($y, [5 => 'x']);
            $mixedKeys = array_merge(['k' => 'v', 5 => 'x'], [5 => 'y']);
            $legacy = array_merge(array(5 => 'x'));
        "#},
        fixed = indoc! {r#"
            <?php

            $y = [7 => 'y'];

            $single = [...[5 => 'x']];
            $twoLiterals = [...[5 => 'x'], ...[7 => 'y']];
            $duplicateKeys = [...[5 => 'x'], ...[5 => 'y']];
            $literalThenVariable = [...[5 => 'x'], ...$y];
            $variableThenLiteral = [...$y, ...[5 => 'x']];
            $mixedKeys = [...['k' => 'v', 5 => 'x'], ...[5 => 'y']];
            $legacy = [...array(5 => 'x')];
        "#}
    }

    test_lint_fix! {
        name = fix_array_literals_with_non_string_keys_are_spread,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            const KEY = 'key';
            $key = 'key';
            $merged = array_merge(['5' => 1], [KEY => 2], [$key => 3], [1.5 => 4], [true => 5], [null => 6]);
        "#},
        fixed = indoc! {r#"
            <?php

            const KEY = 'key';
            $key = 'key';
            $merged = [...['5' => 1], ...[KEY => 2], ...[$key => 3], ...[1.5 => 4], ...[true => 5], ...[null => 6]];
        "#}
    }

    test_lint_fix! {
        name = fix_array_literal_with_non_integer_string_keys_is_inlined,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge(['' => 0, '01' => 1, '-0' => 2, '+5' => 3, ' 5' => 4, '9223372036854775808' => 5]);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = ['' => 0, '01' => 1, '-0' => 2, '+5' => 3, ' 5' => 4, '9223372036854775808' => 5];
        "#}
    }

    test_lint_fix! {
        name = fix_first_argument_array_literal_is_inlined,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge([1, 2], $b, [3, 4]);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [1, 2, ...$b, 3, 4];
        "#}
    }

    test_lint_fix! {
        name = fix_inlined_literal_drops_trailing_comma,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge([1, 2,], $b);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [1, 2, ...$b];
        "#}
    }

    test_lint_fix! {
        name = fix_empty_array_at_end_is_dropped,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, []);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a];
        "#}
    }

    test_lint_fix! {
        name = fix_empty_array_at_start_is_dropped,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge([], $a);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a];
        "#}
    }

    test_lint_fix! {
        name = fix_empty_array_in_middle_is_dropped,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, [], $b);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, ...$b];
        "#}
    }

    test_lint_fix! {
        name = fix_consecutive_empty_arrays_are_dropped,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, [], [], $b);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, ...$b];
        "#}
    }

    test_lint_fix! {
        name = fix_only_empty_array_becomes_empty_literal,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge([]);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [];
        "#}
    }

    test_lint_fix! {
        name = fix_all_empty_arrays_becomes_empty_literal,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge([], []);
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [];
        "#}
    }

    test_lint_fix! {
        name = fix_legacy_empty_array_is_dropped,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, array());
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a];
        "#}
    }

    test_lint_fix! {
        name = fix_call_with_function_call_argument,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            $merged = array_merge($a, get_extras());
        "#},
        fixed = indoc! {r#"
            <?php

            $merged = [...$a, ...get_extras()];
        "#}
    }

    test_lint_fix! {
        name = fix_namespaced_call,
        rule = PreferArraySpreadRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $merged = \array_merge($a, $b);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            $merged = [...$a, ...$b];
        "#}
    }
