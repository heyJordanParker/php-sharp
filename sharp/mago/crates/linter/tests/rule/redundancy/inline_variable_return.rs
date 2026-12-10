use indoc::indoc;
use mago_linter::rule::InlineVariableReturnRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = valid_variable_used_multiple_times,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                log($result);
                return $result;
            }
        "}
    }

    test_lint_success! {
        name = valid_different_variables,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                return $other;
            }
        "}
    }

    test_lint_success! {
        name = valid_complex_return_expression,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                return $result + 1;
            }
        "}
    }

    test_lint_success! {
        name = valid_not_simple_assignment,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result += 1;
                return $result;
            }
        "}
    }

    test_lint_success! {
        name = valid_return_without_value,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                return;
            }
        "}
    }

    test_lint_success! {
        name = valid_not_consecutive,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                doSomething();
                return $result;
            }
        "}
    }

    test_lint_success! {
        name = valid_array_destructuring,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                [$a, $b] = getValues();
                return $a;
            }
        "}
    }

    test_lint_success! {
        name = valid_closure_with_reference_capture,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = function() use (&$result) { return $result; };
                return $result;
            }
        "}
    }

    test_lint_success! {
        name = valid_parenthesized_closure_with_reference_capture,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = (function() use (&$result) { return $result; });
                return $result;
            }
        "}
    }

    test_lint_success! {
        name = valid_by_ref_function_with_variable_return,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function &test(): string {
                $string = '42';
                return $string;
            }
        "}
    }

    test_lint_success! {
        name = valid_by_ref_method_with_variable_return,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function &getRef(): string {
                    $val = 'hello';
                    return $val;
                }
            }
        "}
    }

    test_lint_failure! {
        name = simple_function_call,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = computeResult();
                return $result;
            }
        "}
    }

    test_lint_failure! {
        name = array_literal,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getArray() {
                $arr = [1, 2, 3];
                return $arr;
            }
        "}
    }

    test_lint_failure! {
        name = new_expression,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getInstance() {
                $instance = new MyClass();
                return $instance;
            }
        "}
    }

    test_lint_failure! {
        name = arithmetic_expression,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function calculate() {
                $sum = $a + $b;
                return $sum;
            }
        "}
    }

    test_lint_failure! {
        name = string_literal,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getMessage() {
                $message = 'Hello, world!';
                return $message;
            }
        "}
    }

    test_lint_failure! {
        name = method_chain,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getResult() {
                $result = $this->service->process()->getData();
                return $result;
            }
        "}
    }

    test_lint_failure! {
        name = closure_with_value_capture,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = function() use ($result) { return $result; };
                return $result;
            }
        "}
    }

    test_lint_failure! {
        name = closure_with_different_reference_capture,
        rule = InlineVariableReturnRule,
        code = indoc! {r"
            <?php

            function getValue() {
                $result = function() use (&$other) { return $other; };
                return $result;
            }
        "}
    }
