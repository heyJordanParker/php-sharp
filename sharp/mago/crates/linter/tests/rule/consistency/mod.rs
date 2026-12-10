mod ambiguous_constant_access;
mod ambiguous_function_call;
mod array_style;
mod block_statement;
mod braced_string_interpolation;
mod constant_name;
mod function_name;
mod lowercase_keyword;
mod method_name;
mod no_alias_function;
mod no_alternative_syntax;
mod no_fully_qualified_global_class_like;
mod no_fully_qualified_global_constant;
mod no_fully_qualified_global_function;
mod string_style;
mod variable_name;

use mago_linter::rule::ClassNameRule;
use mago_linter::rule::EnumNameRule;
use mago_linter::rule::FunctionNameRule;
use mago_linter::rule::InterfaceNameRule;
use mago_linter::rule::MethodNameRule;
use mago_linter::rule::PropertyNameRule;
use mago_linter::rule::TraitNameRule;
use mago_linter::rule::VariableNameRule;

use crate::harness::test_lint_success;

    test_lint_success! {
        name = class_name_does_not_suggest_invalid_identifier,
        rule = ClassNameRule,
        code = "<?php class _360_class {}",
    }

    test_lint_success! {
        name = interface_name_does_not_suggest_invalid_identifier,
        rule = InterfaceNameRule,
        code = "<?php interface _360_interface {}",
    }

    test_lint_success! {
        name = trait_name_does_not_suggest_invalid_identifier,
        rule = TraitNameRule,
        code = "<?php trait _360_trait {}",
    }

    test_lint_success! {
        name = enum_name_does_not_suggest_invalid_identifier,
        rule = EnumNameRule,
        code = "<?php enum _360_enum {}",
    }

    test_lint_success! {
        name = function_name_does_not_suggest_invalid_identifier,
        rule = FunctionNameRule,
        code = "<?php function _360_FUNCTION(): void {}",
    }

    test_lint_success! {
        name = method_name_does_not_suggest_invalid_identifier,
        rule = MethodNameRule,
        code = "<?php class Example { public function _360_METHOD(): void {} }",
    }

    test_lint_success! {
        name = property_name_does_not_suggest_invalid_identifier,
        rule = PropertyNameRule,
        code = "<?php class Example { public string $_360_PROPERTY; }",
    }

    test_lint_success! {
        name = variable_name_does_not_suggest_invalid_identifier,
        rule = VariableNameRule,
        code = "<?php $___360 = 1;",
    }
