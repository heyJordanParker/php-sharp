use indoc::indoc;
use mago_linter::rule::NoAssignInArgumentRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_failure! {
        name = assignment_in_function_argument,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            foo($x = 5);
        "}
    }

    test_lint_failure! {
        name = assignment_in_method_argument,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            $obj->method($x = getValue());
        "}
    }

    test_lint_failure! {
        name = assignment_in_static_method_argument,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            MyClass::method($x = 10);
        "}
    }

    test_lint_failure! {
        name = assignment_in_null_safe_method_argument,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            $obj?->method($x = 5);
        "}
    }

    test_lint_failure! {
        name = assignment_with_parentheses,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            foo(($x = 5));
        "}
    }

    test_lint_failure! {
        name = multiple_arguments_with_assignment,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            foo($a, $b = 5, $c);
        "}
    }

    test_lint_failure! {
        name = multiple_arguments_with_assignment_in_partial_arguments,
        rule = NoAssignInArgumentRule,
        count = 1,
        code = indoc! {r"
            <?php

            foo(?, $a, $b = 5, $c);
        "}
    }

    test_lint_success! {
        name = variable_used_as_argument,
        rule = NoAssignInArgumentRule,
        code = indoc! {r"
            <?php

            $x = 5;
            foo($x);
        "}
    }

    test_lint_success! {
        name = variable_used_as_argument_in_partial_arguments,
        rule = NoAssignInArgumentRule,
        code = indoc! {r"
            <?php

            $x = 5;
            foo(?, $x);
        "}
    }

    test_lint_success! {
        name = expression_without_assignment,
        rule = NoAssignInArgumentRule,
        code = indoc! {r"
            <?php

            foo($x + 5);
        "}
    }

    test_lint_success! {
        name = function_call_as_argument,
        rule = NoAssignInArgumentRule,
        code = indoc! {r"
            <?php

            foo(getValue());
        "}
    }
