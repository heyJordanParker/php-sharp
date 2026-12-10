use indoc::indoc;
use mago_linter::rule::StringStyleOption;
use mago_linter::rule::StringStyleRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    fn prefer_interpolation(s: &mut Settings) {
        s.rules.string_style.config.style = StringStyleOption::Interpolation;
    }

    fn prefer_concatenation(s: &mut Settings) {
        s.rules.string_style.config.style = StringStyleOption::Concatenation;
    }

    test_lint_success! {
        name = interpolation_already_used,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            $name = "world";
            echo "Hello, {$name}!";
        "#}
    }

    test_lint_success! {
        name = concat_with_non_interpolable_function_call,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "result: " . strtolower("FOO");
        "#}
    }

    test_lint_success! {
        name = concat_with_static_access,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "class: " . Foo::class;
        "#}
    }

    test_lint_success! {
        name = concat_with_static_access_and_variable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'foo ' . SomeClass::class . $var;
        "#}
    }

    test_lint_success! {
        name = concat_with_function_call_and_variable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'foo ' . someFunction() . $var;
        "#}
    }

    test_lint_success! {
        name = concat_of_two_literals_only,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "foo" . "bar";
        "#}
    }

    test_lint_success! {
        name = concat_of_two_variables_no_literal,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo $a . $b;
        "#}
    }

    test_lint_success! {
        name = concat_with_arithmetic,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "total: " . ($a + $b);
        "#}
    }

    test_lint_failure! {
        name = simple_variable_concat,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "Hello, " . $name . "!";
        "#}
    }

    test_lint_failure! {
        name = property_access_concat,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "value: " . $obj->name;
        "#}
    }

    test_lint_failure! {
        name = variable_prefix_concat,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo $name . " is here";
        "#}
    }

    test_lint_failure! {
        name = method_call_concat,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "result: " . $obj->getName();
        "#}
    }

    test_lint_success! {
        name = concat_with_enum_case_property_not_interpolable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "Hello " . SomeEnum::World->value;
        "#}
    }

    test_lint_success! {
        name = concat_with_class_constant_property_not_interpolable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "greeting: " . Foo::BAR->name;
        "#}
    }

    test_lint_success! {
        name = concat_with_static_method_call_not_interpolable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "result: " . Foo::bar();
        "#}
    }

    test_lint_success! {
        name = concat_with_function_call_not_interpolable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "result: " . strtolower($x);
        "#}
    }

    test_lint_success! {
        name = concat_with_static_property_access_not_interpolable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "value: " . Foo::$bar;
        "#}
    }

    test_lint_success! {
        name = concat_already_used,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "Hello, " . $name . "!";
        "#}
    }

    test_lint_success! {
        name = plain_double_quoted_string,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "no interpolation here";
        "#}
    }

    test_lint_failure! {
        name = simple_interpolation,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "Hello, {$name}!";
        "#}
    }

    test_lint_failure! {
        name = property_interpolation,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "value: {$obj->name}";
        "#}
    }

    test_lint_fix! {
        name = fix_simple_variable_suffix,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "Hello, " . $name . "!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "Hello, {$name}!";
        "#}
    }

    test_lint_fix! {
        name = fix_leading_expression,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo $name . " is here";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "{$name} is here";
        "#}
    }

    test_lint_fix! {
        name = fix_trailing_expression,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "hello " . $name;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "hello {$name}";
        "#}
    }

    test_lint_fix! {
        name = fix_property_access,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "value: " . $obj->name;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "value: {$obj->name}";
        "#}
    }

    test_lint_fix! {
        name = fix_method_call,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "result: " . $obj->getName() . ".";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "result: {$obj->getName()}.";
        "#}
    }

    test_lint_fix! {
        name = fix_nested_property_chain,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "deep: " . $a->b->c->d;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "deep: {$a->b->c->d}";
        "#}
    }

    test_lint_fix! {
        name = fix_null_safe_property_chain,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "maybe: " . $obj?->inner?->name;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "maybe: {$obj?->inner?->name}";
        "#}
    }

    test_lint_fix! {
        name = fix_array_access,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "user " . $users[0] . " logged in";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "user {$users[0]} logged in";
        "#}
    }

    test_lint_fix! {
        name = fix_multiple_expressions,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "hi " . $first . " " . $last . "!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "hi {$first} {$last}!";
        "#}
    }

    test_lint_fix! {
        name = fix_adjacent_expressions,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "key=" . $a . $b . " done";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "key={$a}{$b} done";
        "#}
    }

    test_lint_fix! {
        name = fix_newlines_between_parts,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "Hello, "
                . $name
                . "!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "Hello, {$name}!";
        "#}
    }

    test_lint_fix! {
        name = fix_preserves_double_quote_escapes,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "he said \"hi\" to " . $name;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "he said \"hi\" to {$name}";
        "#}
    }

    test_lint_fix! {
        name = fix_expression_then_expression_then_literal,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo $first . $last . " done";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "{$first}{$last} done";
        "#}
    }

    test_lint_fix! {
        name = fix_literal_then_expression_then_expression,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo "start: " . $first . $last;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "start: {$first}{$last}";
        "#}
    }

    test_lint_success! {
        name = single_quoted_literal_not_fixed,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'foo' . 'bar';
        "#}
    }

    test_lint_fix! {
        name = fix_single_quoted_no_unsafe_chars,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'Hello, ' . $name . '!';
        "#},
        fixed = indoc! {r#"
            <?php

            echo "Hello, {$name}!";
        "#}
    }

    test_lint_fix! {
        name = fix_single_quoted_only_prefix,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'prefix: ' . $value;
        "#},
        fixed = indoc! {r#"
            <?php

            echo "prefix: {$value}";
        "#}
    }

    test_lint_fix! {
        name = fix_single_quoted_only_suffix,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo $name . ' is here';
        "#},
        fixed = indoc! {r#"
            <?php

            echo "{$name} is here";
        "#}
    }

    test_lint_failure! {
        name = single_quoted_with_backslash_not_fixable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'Hello\n' . $name;
        "#}
    }

    test_lint_failure! {
        name = single_quoted_with_dollar_sign_not_fixable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo '$foo ' . $name;
        "#}
    }

    test_lint_failure! {
        name = single_quoted_with_double_quote_not_fixable,
        rule = StringStyleRule,
        settings = prefer_interpolation,
        code = indoc! {r#"
            <?php

            echo 'say "hi" to ' . $name;
        "#}
    }

    test_lint_fix! {
        name = fix_interp_simple_variable,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "Hello, {$name}!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "Hello, " . $name . "!";
        "#}
    }

    test_lint_fix! {
        name = fix_interp_unbraced_variable,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "Hello, $name!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "Hello, " . $name . "!";
        "#}
    }

    test_lint_fix! {
        name = fix_interp_property_access,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "value: {$obj->name}";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "value: " . $obj->name;
        "#}
    }

    test_lint_fix! {
        name = fix_interp_leading_expression,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "{$name} is here";
        "#},
        fixed = indoc! {r#"
            <?php

            echo $name . " is here";
        "#}
    }

    test_lint_fix! {
        name = fix_interp_trailing_expression,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "hello {$name}";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "hello " . $name;
        "#}
    }

    test_lint_fix! {
        name = fix_interp_multiple_expressions,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "hi {$first} {$last}!";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "hi " . $first . " " . $last . "!";
        "#}
    }

    test_lint_fix! {
        name = fix_interp_adjacent_expressions,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "key={$a}{$b} done";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "key=" . $a . $b . " done";
        "#}
    }

    test_lint_fix! {
        name = fix_interp_only_expression,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "{$name}";
        "#},
        fixed = indoc! {r#"
            <?php

            echo $name;
        "#}
    }

    test_lint_fix! {
        name = fix_interp_preserves_escapes,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "he said \"hi\" to {$name}";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "he said \"hi\" to " . $name;
        "#}
    }

    test_lint_fix! {
        name = fix_interp_array_access,
        rule = StringStyleRule,
        settings = prefer_concatenation,
        code = indoc! {r#"
            <?php

            echo "user {$users[0]} logged in";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "user " . $users[0] . " logged in";
        "#}
    }
