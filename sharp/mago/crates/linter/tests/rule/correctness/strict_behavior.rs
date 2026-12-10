use indoc::indoc;
use mago_linter::rule::StrictBehaviorRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = in_array_with_strict_true_positional,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(1, [1, 2, 3], true);
        "#}
    }

    test_lint_success! {
        name = in_array_with_strict_true_named,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(1, [1, 2, 3], strict: true);
        "#}
    }

    test_lint_failure! {
        name = in_array_without_strict_is_flagged,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(1, ['foo', 'bar', 'baz']);
        "#}
    }

    test_lint_fix! {
        name = fix_in_array_appends_named_argument,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(1, ['foo', 'bar', 'baz']);
        "#},
        fixed = indoc! {r#"
            <?php

            in_array(1, ['foo', 'bar', 'baz'], strict: true);
        "#}
    }

    test_lint_fix! {
        name = fix_array_search_appends_named_argument,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            array_search('x', $values);
        "#},
        fixed = indoc! {r#"
            <?php

            array_search('x', $values, strict: true);
        "#}
    }

    test_lint_fix! {
        name = fix_base64_decode_appends_named_argument,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            base64_decode($input);
        "#},
        fixed = indoc! {r#"
            <?php

            base64_decode($input, strict: true);
        "#}
    }

    test_lint_fix! {
        name = fix_array_keys_with_search_value_appends_named_argument,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            array_keys($values, 'needle');
        "#},
        fixed = indoc! {r#"
            <?php

            array_keys($values, 'needle', strict: true);
        "#}
    }

    test_lint_fix! {
        name = fix_reuses_trailing_comma,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(1, ['foo', 'bar', 'baz'],);
        "#},
        fixed = indoc! {r#"
            <?php

            in_array(1, ['foo', 'bar', 'baz'], strict: true,);
        "#}
    }

    test_lint_fix! {
        name = fix_preserves_multiline_call,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            in_array(
                $needle,
                $haystack,
            );
        "#},
        fixed = indoc! {r#"
            <?php

            in_array(
                $needle,
                $haystack,
             strict: true,);
        "#}
    }

    test_lint_success! {
        name = array_keys_without_search_value_is_not_flagged,
        rule = StrictBehaviorRule,
        code = indoc! {r#"
            <?php

            array_keys($values);
        "#}
    }
