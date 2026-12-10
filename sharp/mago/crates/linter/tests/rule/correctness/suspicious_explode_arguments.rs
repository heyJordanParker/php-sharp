use indoc::indoc;
use mago_linter::rule::SuspiciousExplodeArgumentsRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = warns_when_second_argument_is_a_short_literal,
        rule = SuspiciousExplodeArgumentsRule,
        count = 1,
        code = indoc! {r"
            <?php

            $parts = explode($sentence, ' ');
        "},
    }

    test_lint_failure! {
        name = warns_when_both_literals_and_second_is_shorter,
        rule = SuspiciousExplodeArgumentsRule,
        count = 1,
        code = indoc! {r"
            <?php

            $parts = explode('hello', ',');
        "},
    }

    test_lint_success! {
        name = allows_separator_first,
        rule = SuspiciousExplodeArgumentsRule,
        code = indoc! {r"
            <?php

            $parts = explode(' ', $sentence);
        "},
    }

    test_lint_success! {
        name = allows_short_literal_separator_first,
        rule = SuspiciousExplodeArgumentsRule,
        code = indoc! {r"
            <?php

            $parts = explode(',', 'hello');
        "},
    }

    test_lint_success! {
        name = allows_non_literal_arguments,
        rule = SuspiciousExplodeArgumentsRule,
        code = indoc! {r"
            <?php

            $parts = explode($separator, $sentence);
        "},
    }

    test_lint_success! {
        name = allows_long_second_literal,
        rule = SuspiciousExplodeArgumentsRule,
        code = indoc! {r"
            <?php

            $parts = explode($separator, 'this is a long sentence');
        "},
    }
