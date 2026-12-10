use indoc::indoc;
use mago_linter::rule::ConstantNameRule;

use crate::harness::test_lint_success;

    test_lint_success! {
        name = does_not_suggest_invalid_identifier,
        rule = ConstantNameRule,
        code = indoc! {r"
            <?php

            const _360_TODO_FILTERS = '360TodoFilters';

            final class Filters
            {
                public const _360_TODO_FILTERS = '360TodoFilters';
            }
        "}
    }
