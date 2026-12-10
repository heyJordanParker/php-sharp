use mago_linter::rule::NoLiteralNamespaceStringRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = normal_string,
        rule = NoLiteralNamespaceStringRule,
        code = r#"
            <?php

            $name = 'hello world';
        "#
    }

    test_lint_failure! {
        name = two_segment_namespace_string,
        rule = NoLiteralNamespaceStringRule,
        code = r#"
            <?php

            $name = 'Vendor\Module';
        "#
    }

    test_lint_failure! {
        name = three_segment_namespace_string,
        rule = NoLiteralNamespaceStringRule,
        code = r#"
            <?php

            $className = 'App\Models\User';
        "#
    }

    test_lint_failure! {
        name = double_backslash_namespace_string,
        rule = NoLiteralNamespaceStringRule,
        code = r#"
            <?php

            $className = 'App\\Models\\User';
        "#
    }
