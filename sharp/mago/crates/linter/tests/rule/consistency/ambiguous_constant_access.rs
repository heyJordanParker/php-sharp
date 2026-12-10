use indoc::indoc;
use mago_linter::rule::AmbiguousConstantAccessRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = imported_constant_is_not_ambiguous,
        rule = AmbiguousConstantAccessRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const PHP_VERSION;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_success! {
        name = fully_qualified_constant_is_not_ambiguous,
        rule = AmbiguousConstantAccessRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $version = \PHP_VERSION;
        "#}
    }

    test_lint_success! {
        name = global_scope_constant_is_not_ambiguous,
        rule = AmbiguousConstantAccessRule,
        code = indoc! {r#"
            <?php

            $version = PHP_VERSION;
        "#}
    }

    test_lint_success! {
        name = compile_time_constants_are_not_flagged,
        rule = AmbiguousConstantAccessRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = true;
            $b = false;
            $c = null;
            $d = STDIN;
            $e = STDOUT;
            $f = STDERR;
        "#}
    }

    test_lint_failure! {
        name = unqualified_constant_in_namespace,
        rule = AmbiguousConstantAccessRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_failure! {
        name = multiple_unqualified_constants,
        rule = AmbiguousConstantAccessRule,
        count = 2,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = PHP_VERSION;
            $b = PHP_INT_MAX;
        "#}
    }
