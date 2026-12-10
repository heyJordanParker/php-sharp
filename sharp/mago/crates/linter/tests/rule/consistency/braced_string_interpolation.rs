use indoc::indoc;
use mago_linter::rule::BracedStringInterpolationRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = already_braced_variable,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $name = 'world';
            echo "Hello, {$name}!";
        "#}
    }

    test_lint_success! {
        name = already_braced_array_access,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            echo "author-{$o['user_id']}";
        "#}
    }

    test_lint_success! {
        name = already_braced_property_access,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            echo "value: {$obj->foo}";
        "#}
    }

    test_lint_success! {
        name = no_interpolation_literal_only,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            echo "plain string with no interpolation";
        "#}
    }

    test_lint_failure! {
        name = unbraced_simple_variable,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $name = 'world';
            echo "Hello, $name!";
        "#}
    }

    test_lint_failure! {
        name = unbraced_array_access_bareword,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            echo "author-$o[user_id]";
        "#}
    }

    test_lint_failure! {
        name = unbraced_property_access,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            echo "value: $obj->foo";
        "#}
    }

    test_lint_fix! {
        name = fix_bareword_array_key_is_quoted,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            print "hasauthorinfo author-$o[user_id]\n";
        "#},
        fixed = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            print "hasauthorinfo author-{$o['user_id']}\n";
        "#}
    }

    test_lint_fix! {
        name = fix_simple_variable,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $name = 'world';
            echo "Hello, $name!";
        "#},
        fixed = indoc! {r#"
            <?php

            $name = 'world';
            echo "Hello, {$name}!";
        "#}
    }

    test_lint_fix! {
        name = fix_array_access_with_numeric_index_is_not_quoted,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = [10, 20, 30];
            echo "first-$o[0]";
        "#},
        fixed = indoc! {r#"
            <?php

            $o = [10, 20, 30];
            echo "first-{$o[0]}";
        "#}
    }

    test_lint_fix! {
        name = fix_array_access_with_variable_index_is_not_quoted,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = [1 => 'a'];
            $i = 1;
            echo "val-$o[$i]";
        "#},
        fixed = indoc! {r#"
            <?php

            $o = [1 => 'a'];
            $i = 1;
            echo "val-{$o[$i]}";
        "#}
    }

    test_lint_fix! {
        name = fix_property_access,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            echo "value: $obj->foo suffix";
        "#},
        fixed = indoc! {r#"
            <?php

            echo "value: {$obj->foo} suffix";
        "#}
    }

    test_lint_fix! {
        name = fix_multiple_interpolations_in_one_string,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            $name = 'alice';
            echo "user $name id $o[user_id] done";
        "#},
        fixed = indoc! {r#"
            <?php

            $o = ['user_id' => 77];
            $name = 'alice';
            echo "user {$name} id {$o['user_id']} done";
        "#}
    }

    test_lint_fix! {
        name = fix_bareword_key_in_heredoc,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['k' => 1];
            echo <<<EOT
            value $o[k] end
            EOT;
        "#},
        fixed = indoc! {r#"
            <?php

            $o = ['k' => 1];
            echo <<<EOT
            value {$o['k']} end
            EOT;
        "#}
    }

    test_lint_fix! {
        name = fix_back_to_back_interpolations,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $o = ['a' => 1, 'b' => 2];
            echo "$o[a]$o[b]";
        "#},
        fixed = indoc! {r#"
            <?php

            $o = ['a' => 1, 'b' => 2];
            echo "{$o['a']}{$o['b']}";
        "#}
    }

    test_lint_fix! {
        name = fix_back_to_back_simple_variables,
        rule = BracedStringInterpolationRule,
        code = indoc! {r#"
            <?php

            $comma = ",";
            $y = 55;
            print "$comma$y by guests";
        "#},
        fixed = indoc! {r#"
            <?php

            $comma = ",";
            $y = 55;
            print "{$comma}{$y} by guests";
        "#}
    }
