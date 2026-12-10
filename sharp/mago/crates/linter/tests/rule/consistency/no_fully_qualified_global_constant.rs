use indoc::indoc;
use mago_linter::rule::NoFullyQualifiedGlobalConstantRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = imported_constant_is_not_flagged,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const PHP_VERSION;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = global_scope_fq_constant_drops_leading_slash,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            $version = \PHP_VERSION;
        "#},
        fixed = indoc! {r#"
            <?php

            $version = PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = global_scope_namespaced_constant_is_imported,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            $v = \App\Config\VERSION;
        "#},
        fixed = indoc! {r#"
            <?php

            use const App\Config\VERSION;

            $v = VERSION;
        "#}
    }

    test_lint_success! {
        name = global_scope_fq_true_false_null_not_flagged,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            $a = \true;
            $b = \false;
            $c = \null;
        "#}
    }

    test_lint_success! {
        name = fq_true_false_null_not_flagged,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \true;
            $b = \false;
            $c = \null;
        "#}
    }

    test_lint_failure! {
        name = fq_constant_access_in_namespace,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $version = \PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = fix_fq_constant_adds_use_const,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $version = \PHP_VERSION;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use const PHP_VERSION;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = fix_three_fq_constants_in_one_pass,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \PHP_VERSION;
            $b = \PHP_EOL;
            $c = \PHP_INT_MAX;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use const PHP_VERSION;

            use const PHP_EOL;

            use const PHP_INT_MAX;

            $a = PHP_VERSION;
            $b = PHP_EOL;
            $c = PHP_INT_MAX;
        "#}
    }

    test_lint_fix! {
        name = fix_many_references_to_same_fq_constant_one_use,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \PHP_EOL;
            $b = \PHP_EOL;
            $c = \PHP_EOL;
            $d = \PHP_EOL;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use const PHP_EOL;

            $a = PHP_EOL;
            $b = PHP_EOL;
            $c = PHP_EOL;
            $d = PHP_EOL;
        "#}
    }

    test_lint_fix! {
        name = fix_fq_constant_appends_after_existing_use_const,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const PHP_EOL;

            $version = \PHP_VERSION;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use const PHP_EOL;
            use const PHP_VERSION;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = fix_fq_constant_appends_after_last_of_several_existing_uses,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const PHP_EOL;
            use const PHP_INT_MAX;
            use const PHP_INT_MIN;

            $version = \PHP_VERSION;
        "#},
        fixed = indoc! {r#"
            <?php

            namespace App;

            use const PHP_EOL;
            use const PHP_INT_MAX;
            use const PHP_INT_MIN;
            use const PHP_VERSION;

            $version = PHP_VERSION;
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_local_constant,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            const PHP_VERSION = "9.0";

            $v = \PHP_VERSION;
        "#}
    }

    test_lint_failure! {
        name = fix_declined_when_short_name_conflicts_with_existing_use_const,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const Other\PHP_VERSION;

            $v = \PHP_VERSION;
        "#}
    }

    test_lint_fix! {
        name = fix_fq_constants_in_multiple_braced_namespaces_independent,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace A {
                $x = \PHP_EOL;
            }

            namespace B {
                $y = \PHP_EOL;
            }
        "#},
        fixed = indoc! {r#"
            <?php

            namespace A {

            use const PHP_EOL;
                $x = PHP_EOL;
            }

            namespace B {

            use const PHP_EOL;
                $y = PHP_EOL;
            }
        "#}
    }

    test_lint_success! {
        name = fq_constant_via_existing_aliased_use_const_not_flagged_after_rewrite,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            use const PHP_VERSION as VERSION;

            $v = VERSION;
        "#}
    }

    test_lint_success! {
        name = short_reference_in_global_is_not_flagged,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            $v = PHP_VERSION;
        "#}
    }

    test_lint_success! {
        name = lowercase_true_false_null_in_namespace_not_flagged,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App;

            $a = \True;
            $b = \FALSE;
            $c = \Null;
        "#}
    }

    test_lint_success! {
        name = fq_constant_in_nested_sub_namespace_unrelated_aliased_use,
        rule = NoFullyQualifiedGlobalConstantRule,
        code = indoc! {r#"
            <?php

            namespace App\Sub;

            use const Other\HELPER;

            $x = HELPER;
        "#}
    }
