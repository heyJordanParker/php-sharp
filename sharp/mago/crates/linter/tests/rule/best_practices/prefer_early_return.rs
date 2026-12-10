use indoc::indoc;
use mago_linter::rule::PreferEarlyReturnRule;

use crate::harness::test_lint_fix;

    test_lint_fix! {
        name = fix_without_comments_keeps_compact_shape,
        rule = PreferEarlyReturnRule,
        code = indoc! {r"
            <?php

            function process($node) {
                if (is_array($node)) {
                    handle($node);
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            function process($node) {
                if (!(is_array($node))) { return; }

            handle($node);
            }
        "}
    }

    test_lint_fix! {
        name = fix_preserves_leading_comment,
        rule = PreferEarlyReturnRule,
        code = indoc! {r"
            <?php

            function process($node) {
                if (is_array($node)) {
                    // keep only array nodes
                    handle($node);
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            function process($node) {
                if (!(is_array($node))) { return; }

                    // keep only array nodes
                    handle($node);
            }
        "}
    }

    test_lint_fix! {
        name = fix_method_body,
        rule = PreferEarlyReturnRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function bar($condition) {
                    if ($condition) {
                        doSomething();
                    }
                }
            }
        "},
        fixed = indoc! {r"
            <?php

            class Foo {
                public function bar($condition) {
                    if (!($condition)) { return; }

            doSomething();
                }
            }
        "}
    }
