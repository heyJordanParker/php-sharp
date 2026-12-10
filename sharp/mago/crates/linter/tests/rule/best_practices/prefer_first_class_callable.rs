use indoc::indoc;
use mago_linter::rule::PreferFirstClassCallableRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = method_on_function_result_with_no_arguments,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            function getSomeClass() { return new SomeClass(); }

            run(fn() => getSomeClass()->method());
        "#}
    }

    test_lint_success! {
        name = method_on_function_result,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            function getSomeClass() { return new SomeClass(); }

            run(fn($x) => getSomeClass()->method($x));
        "#}
    }

    test_lint_success! {
        name = null_safe_method_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $someClass = new SomeClass();

            run(fn($x) => $someClass?->method($x));
        "#}
    }

    test_lint_success! {
        name = dynamic_method_name,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $someClass = new SomeClass();
            $method = "method";

            run(fn($x) => $someClass->$method($x));
        "#}
    }

    test_lint_success! {
        name = closure_method_on_function_result,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            function getSomeClass() { return new SomeClass(); }

            run(function($x) { return getSomeClass()->method($x); });
        "#}
    }

    test_lint_success! {
        name = closure_with_reference_captured_callee,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $callable = "strlen";

            run(function($x) use (&$callable) { return $callable($x); });
        "#}
    }

    test_lint_success! {
        name = closure_with_reference_captured_method_object,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $obj = new SomeClass();

            run(function($x) use (&$obj) { return $obj->method($x); });
        "#}
    }

    test_lint_success! {
        name = simple_function_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            run(fn($x) => strlen($x));
        "#}
    }

    test_lint_success! {
        name = closure_with_function_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $unused = null;

            run(function($x) use (&$unused) { return strlen($x); });
        "#}
    }

    test_lint_failure! {
        name = simple_method_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            run(fn($x) => $this->method($x));
        "#}
    }

    test_lint_failure! {
        name = simple_static_method_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            run(fn($x) => SomeClass::method($x));
        "#}
    }

    test_lint_failure! {
        name = closure_method_call_with_non_callee_reference_capture,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            $unused = null;
            $obj = new SomeClass();

            run(function($x) use (&$unused, $obj) { return $obj->method($x); });
        "#}
    }

    test_lint_failure! {
        name = function_call_detected_when_check_functions_enabled,
        rule = PreferFirstClassCallableRule,
        settings = |s: &mut Settings| {
            s.rules.prefer_first_class_callable.config.check_functions = true;
        },
        code = indoc! {r#"
            <?php

            run(fn($x) => strlen($x));
        "#}
    }

    test_lint_failure! {
        name = closure_function_call_detected_when_check_functions_enabled,
        rule = PreferFirstClassCallableRule,
        settings = |s: &mut Settings| {
            s.rules.prefer_first_class_callable.config.check_functions = true;
        },
        code = indoc! {r#"
            <?php

            run(function($x) { return strlen($x); });
        "#}
    }

    test_lint_failure! {
        name = variable_function_call_detected_when_check_functions_enabled,
        rule = PreferFirstClassCallableRule,
        settings = |s: &mut Settings| {
            s.rules.prefer_first_class_callable.config.check_functions = true;
        },
        code = indoc! {r#"
            <?php

            run(fn($x) => $callback($x));
        "#}
    }

    test_lint_success! {
        name = spread_array_into_variadic_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            array_map(static fn(array $nums): int => Calculator::sum(...$nums), $groups);
        "#}
    }

    test_lint_success! {
        name = closure_spread_array_into_variadic_call,
        rule = PreferFirstClassCallableRule,
        code = indoc! {r#"
            <?php

            array_map(function(array $nums) { return Calculator::sum(...$nums); }, $groups);
        "#}
    }

    test_lint_success! {
        name = spread_array_into_function_call,
        rule = PreferFirstClassCallableRule,
        settings = |s: &mut Settings| {
            s.rules.prefer_first_class_callable.config.check_functions = true;
        },
        code = indoc! {r#"
            <?php

            array_map(fn(array $args) => some_function(...$args), $groups);
        "#}
    }
