use indoc::indoc;
use mago_linter::rule::NoAliasFunctionRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = canonical_implode_not_flagged,
        rule = NoAliasFunctionRule,
        code = indoc! {r#"
            <?php

            $str = implode(",", $arr);
        "#}
    }

    test_lint_failure! {
        name = alias_join_flagged,
        rule = NoAliasFunctionRule,
        code = indoc! {r#"
            <?php

            $str = join(",", $arr);
        "#}
    }

    test_lint_failure! {
        name = alias_sizeof_flagged,
        rule = NoAliasFunctionRule,
        code = indoc! {r#"
            <?php

            $len = sizeof($arr);
        "#}
    }

    test_lint_fix! {
        name = fix_join_to_implode,
        rule = NoAliasFunctionRule,
        code = indoc! {r#"
            <?php

            $str = join(",", $arr);
        "#},
        fixed = indoc! {r#"
            <?php

            $str = implode(",", $arr);
        "#}
    }
