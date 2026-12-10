use indoc::indoc;
use mago_linter::rule::PreferExplodeOverPregSplitRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = pattern_with_meta_chars_is_not_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/\s+/', $s);
        "#}
    }

    test_lint_success! {
        name = pattern_with_modifier_is_not_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /i', $s);
        "#}
    }

    test_lint_success! {
        name = pattern_with_nonzero_flags_is_not_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s, -1, PREG_SPLIT_NO_EMPTY);
        "#}
    }

    test_lint_success! {
        name = non_literal_pattern_is_not_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split($pattern, $s);
        "#}
    }

    test_lint_success! {
        name = pattern_with_dash_is_not_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/a-z/', $s);
        "#}
    }

    test_lint_failure! {
        name = simple_comma_separator_is_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s);
        "#}
    }

    test_lint_failure! {
        name = hash_delimited_separator_is_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('#abc#', $s);
        "#}
    }

    test_lint_failure! {
        name = zero_flags_argument_is_flagged,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s, -1, 0);
        "#}
    }

    test_lint_fix! {
        name = fix_simple_comma_separator,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode(', ', $s);
        "#}
    }

    test_lint_fix! {
        name = fix_with_limit,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s, 3);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode(', ', $s, 3);
        "#}
    }

    test_lint_fix! {
        name = fix_drops_zero_flags,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('/, /', $s, -1, 0);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode(', ', $s, -1);
        "#}
    }

    test_lint_fix! {
        name = fix_hash_delimited_pattern,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split('#abc#', $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode('abc', $s);
        "#}
    }

    test_lint_fix! {
        name = fix_hash_delimited_pattern_in_namespace,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $parts = preg_split('#abc#', $s);
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            $parts = \explode('abc', $s);
        "#}
    }

    test_lint_fix! {
        name = fix_separator_with_newline_escapes_to_double_quoted,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split("/\n\n/", $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode("\n\n", $s);
        "#}
    }

    test_lint_fix! {
        name = fix_separator_with_tab_escapes_to_double_quoted,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split("/\t/", $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode("\t", $s);
        "#}
    }

    test_lint_fix! {
        name = fix_separator_with_crlf_escapes_to_double_quoted,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split("/\r\n/", $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode("\r\n", $s);
        "#}
    }

    test_lint_fix! {
        name = fix_separator_with_arbitrary_control_byte_uses_hex_escape,
        rule = PreferExplodeOverPregSplitRule,
        code = indoc! {r#"
            <?php

            $parts = preg_split("/\x01/", $s);
        "#},
        fixed = indoc! {r#"
            <?php

            $parts = explode("\x01", $s);
        "#}
    }
