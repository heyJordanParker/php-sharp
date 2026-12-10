use indoc::indoc;
use mago_linter::rule::DeprecatedShellExecuteStringRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = deprecated_shell_execute_string,
        rule = DeprecatedShellExecuteStringRule,
        code = indoc! {r"
            <?php

            `ls -l`;
        "}
    }

    test_lint_success! {
        name = shell_exec_not_flagged,
        rule = DeprecatedShellExecuteStringRule,
        code = indoc! {r"
            <?php

            shell_exec('ls -l');
        "}
    }
