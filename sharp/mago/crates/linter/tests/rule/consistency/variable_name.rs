use indoc::indoc;
use mago_linter::rule::VariableNameRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = snake_case_variable_success,
        rule = VariableNameRule,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.camel = false;
            s.rules.variable_name.config.either = false;
        },
        code = indoc! {r#"
            <?php

            $_ = 1;
            $_foo_bar = 1;
            $bar_baz = 2;
            function foo($qux) {}
        "#}
    }

    test_lint_success! {
        name = camel_case_success,
        rule = VariableNameRule,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.camel = true;
            s.rules.variable_name.config.either = false;
        },
        code = "<?php $myVariableName = 1; $simple = 2;"
    }

    test_lint_success! {
        name = either_case_success,
        rule = VariableNameRule,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.either = true;
        },
        code = "<?php $snake_case = 1; $camelCase = 2;"
    }

    test_lint_success! {
        name = leading_special_chars_success,
        rule = VariableNameRule,
        settings = |s: &mut Settings| { s.rules.variable_name.config.camel = false; },
        code = "<?php $__hidden_variable = 1; $v1_name = 2;"
    }

    test_lint_success! {
        name = special_variables_ignored,
        rule = VariableNameRule,
        code = "<?php $this->foo = $_GET; $GLOBALS['x'] = 1; $argv = [];"
    }

    test_lint_success! {
        name = parameter_naming_success,
        rule = VariableNameRule,
        settings = |s: &mut Settings| { s.rules.variable_name.config.camel = false; },
        code = "<?php function test($valid_param, $another_one) {}"
    }

    test_lint_success! {
        name = skip_parameter_checks,
        rule = VariableNameRule,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.check_parameters = false;
            s.rules.variable_name.config.camel = true;
        },
        code = "<?php function test($bad_snake_param) {}"
    }

    test_lint_success! {
        name = promoted_properties_ignored,
        rule = VariableNameRule,
        code = "<?php class Foo { public function __construct(public int $some_Property) {} }"
    }

    test_lint_success! {
        name = complex_assignments_ignored,
        rule = VariableNameRule,
        code = "<?php $obj->SomeProp = 1; $$dynamic_Var = 2;"
    }

    test_lint_failure! {
        name = snake_case_variable_failure,
        rule = VariableNameRule,
        count = 2,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.camel = false;
            s.rules.variable_name.config.either = false;
        },
        code = indoc! {r#"
            <?php

            $_ = 1; // OK
            $_fooBar = 1;
            $barBaz = 2;
            function foo($qux) {} // ok
        "#}
    }

    test_lint_failure! {
        name = camel_case_failure,
        rule = VariableNameRule,
        count = 1,
        settings = |s: &mut Settings| {
            s.rules.variable_name.config.camel = true;
            s.rules.variable_name.config.either = false;
        },
        code = "<?php $my_variable_name = 1;"
    }

    test_lint_failure! {
        name = pascal_case_failure,
        rule = VariableNameRule,
        count = 1,
        settings = |s: &mut Settings| { s.rules.variable_name.config.either = true; },
        code = "<?php $MyVariable = 1;"
    }
