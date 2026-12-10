use indoc::indoc;
use mago_linter::rule::NoRedundantStringConcatRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;

    test_lint_failure! {
        name = chained_concatenation_reports_a_single_issue,
        rule = NoRedundantStringConcatRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $foo = 'a' . 'b' . 'c' . 'd' . 'e' . 'f' . 'g' . 'h' . 'i' . 'j' . 'k';
        "#},
    }

    test_lint_failure! {
        name = each_mergeable_run_reports_its_own_issue,
        rule = NoRedundantStringConcatRule,
        count = 2,
        code = indoc! {r#"
            <?php

            $foo = 'a' . 'b' . $middle . 'c' . 'd';
        "#},
    }

    test_lint_fix! {
        name = single_concatenation_is_merged,
        rule = NoRedundantStringConcatRule,
        code = indoc! {r#"
            <?php

            $foo = 'Hello' . ' World';
        "#},
        fixed = indoc! {r#"
            <?php

            $foo = 'Hello World';
        "#},
    }

    test_lint_fix! {
        name = chained_concatenation_is_merged_in_one_pass,
        rule = NoRedundantStringConcatRule,
        code = indoc! {r#"
            <?php

            $foo = 'mything' . 'myotherthing' . 'somethingelse';
        "#},
        fixed = indoc! {r#"
            <?php

            $foo = 'mythingmyotherthingsomethingelse';
        "#},
    }
