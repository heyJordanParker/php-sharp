use indoc::indoc;
use mago_linter::rule::IneffectiveFormatIgnoreRegionRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    // Valid uses - should NOT produce warnings

    test_lint_success! {
        name = valid_between_statements,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            $a = 1;
            // @mago-format-ignore-start
            $b = 2;  $c = 3;  // multiple on same line
            // @mago-format-ignore-end
            $d = 4;
        "#}
    }

    test_lint_success! {
        name = valid_multiple_statements_in_region,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            // @mago-format-ignore-start
            $a = 1;
            $b = 2;
            $c = 3;
            // @mago-format-ignore-end
        "#}
    }

    test_lint_success! {
        name = valid_no_end_marker,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            // @mago-format-ignore-start
            $a = 1;
            $b = 2;
        "#}
    }

    test_lint_success! {
        name = valid_in_function_body,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            function foo() {
                // @mago-format-ignore-start
                $a=1;  $b=2;
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_class_body,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            class Foo {
                // @mago-format-ignore-start
                public const A = 1;
                public const B = 2;
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_trait,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            trait MyTrait {
                // @mago-format-ignore-start
                public $a = 1;
                public $b = 2;
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_interface,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            interface MyInterface {
                // @mago-format-ignore-start
                public const A = 1;
                public function foo();
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_enum,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            enum Status: int {
                // @mago-format-ignore-start
                case A = 1;
                case B = 2;
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_anonymous_class,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            $obj = new class {
                // @mago-format-ignore-start
                public const A = 1;
                public $prop = 2;
                // @mago-format-ignore-end
            };
        "#}
    }

    test_lint_success! {
        name = valid_mixed_members,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            class Foo {
                // @mago-format-ignore-start
                public const A = 1;
                public $prop = 2;
                public function foo() {}
                // @mago-format-ignore-end
            }
        "#}
    }

    test_lint_success! {
        name = no_markers_at_all,
        rule = IneffectiveFormatIgnoreRegionRule,
        code = indoc! {r#"
            <?php

            $a = 1;
            $b = 2;
        "#}
    }

    // Invalid uses - SHOULD produce warnings

    test_lint_failure! {
        name = invalid_inside_function_call_args,
        rule = IneffectiveFormatIgnoreRegionRule,
        count = 1,
        code = indoc! {r#"
            <?php

            foo( // @mago-format-ignore-start
                $x,
                $y
            // @mago-format-ignore-end
            );
        "#}
    }

    test_lint_failure! {
        name = invalid_inside_array,
        rule = IneffectiveFormatIgnoreRegionRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $arr = [ // @mago-format-ignore-start
                1,
                2,
                3
            // @mago-format-ignore-end
            ];
        "#}
    }

    test_lint_failure! {
        name = invalid_inside_method_chain,
        rule = IneffectiveFormatIgnoreRegionRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $result = $foo // @mago-format-ignore-start
                ->bar()
                ->baz()
            // @mago-format-ignore-end
            ;
        "#}
    }
