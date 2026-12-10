use indoc::indoc;
use mago_linter::rule::NoRedundantReadonlyRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = readonly_class_promoted_without_readonly,
        rule = NoRedundantReadonlyRule,
        code = indoc! {r"
            <?php

            readonly class Foo {
                public function __construct(
                    public string $bar,
                ) {}
            }
        "}
    }

    test_lint_success! {
        name = non_readonly_class_with_readonly_promoted,
        rule = NoRedundantReadonlyRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function __construct(
                    public readonly string $bar,
                ) {}
            }
        "}
    }

    test_lint_success! {
        name = non_readonly_class_with_readonly_property,
        rule = NoRedundantReadonlyRule,
        code = indoc! {r"
            <?php

            class Foo {
                public readonly string $bar;
            }
        "}
    }

    test_lint_failure! {
        name = readonly_class_with_readonly_promoted,
        rule = NoRedundantReadonlyRule,
        code = indoc! {r"
            <?php

            readonly class Foo {
                public function __construct(
                    public readonly string $bar,
                ) {}
            }
        "}
    }

    test_lint_failure! {
        name = readonly_class_with_readonly_property,
        rule = NoRedundantReadonlyRule,
        code = indoc! {r"
            <?php

            readonly class Foo {
                public readonly string $bar;
            }
        "}
    }

    test_lint_failure! {
        name = readonly_class_with_both_redundant,
        rule = NoRedundantReadonlyRule,
        count = 2,
        code = indoc! {r"
            <?php

            readonly class Foo {
                public readonly string $bar;

                public function __construct(
                    public readonly string $baz,
                ) {}
            }
        "}
    }
