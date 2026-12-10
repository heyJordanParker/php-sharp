use indoc::indoc;
use mago_linter::rule::NoLiteralPasswordRule;

use crate::harness::test_lint_success;

    test_lint_success! {
        name = allow_cli_flags,
        rule = NoLiteralPasswordRule,
        code = indoc! {r"
            <?php

            $arg = '--password';

            if ($arg === '--password' || $arg === '-p') {
                // do something
            }
        "}
    }
