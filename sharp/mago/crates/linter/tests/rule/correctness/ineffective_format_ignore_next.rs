use indoc::indoc;
use mago_linter::rule::IneffectiveFormatIgnoreNextRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = valid_before_statement,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            $a = 1;
            // @mago-format-ignore-next
            $b=2;  $c=3;
            $d = 4;
        "#}
    }

    test_lint_success! {
        name = valid_before_const,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            // @mago-format-ignore-next
            const GRID = [
              [1, 2, 3], [1, 2, ], [0,    0],
            ];
        "#}
    }

    test_lint_success! {
        name = valid_in_function_body,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            function foo() {
                // @mago-format-ignore-next
                $a=1;  $b=2;
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_class_body,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            class Foo {
                // @mago-format-ignore-next
                public const GRID = [
                  [1, 2, 3], [1, 2, ], [0,    0],
                ];
            }
        "#}
    }

    test_lint_success! {
        name = valid_before_property,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            class Foo {
                // @mago-format-ignore-next
                public $prop = 123;
            }
        "#}
    }

    test_lint_success! {
        name = valid_before_method,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            class Foo {
                // @mago-format-ignore-next
                public function foo() {}
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_trait,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            trait MyTrait {
                // @mago-format-ignore-next
                public $prop = 123;
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_interface,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            interface MyInterface {
                // @mago-format-ignore-next
                public function foo();
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_enum,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            enum Status: int {
                // @mago-format-ignore-next
                case Pending = 1;
            }
        "#}
    }

    test_lint_success! {
        name = valid_in_anonymous_class,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            $obj = new class {
                // @mago-format-ignore-next
                public const A = 1;
            };
        "#}
    }

    test_lint_success! {
        name = valid_before_trait_use,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            trait SomeTrait {}

            class Foo {
                // @mago-format-ignore-next
                use SomeTrait;
            }
        "#}
    }

    test_lint_success! {
        name = valid_multiple_markers,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            // @mago-format-ignore-next
            $a=1;
            // @mago-format-ignore-next
            $b=2;
        "#}
    }

    test_lint_success! {
        name = no_markers_at_all,
        rule = IneffectiveFormatIgnoreNextRule,
        code = indoc! {r#"
            <?php

            $a = 1;
            $b = 2;
        "#}
    }

    test_lint_failure! {
        name = invalid_inside_array,
        rule = IneffectiveFormatIgnoreNextRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $arr = [ // @mago-format-ignore-next
                1,
                2,
                3
            ];
        "#}
    }

    test_lint_failure! {
        name = invalid_inside_function_call,
        rule = IneffectiveFormatIgnoreNextRule,
        count = 1,
        code = indoc! {r#"
            <?php

            foo( // @mago-format-ignore-next
                $x,
                $y
            );
        "#}
    }

    test_lint_failure! {
        name = invalid_inside_method_chain,
        rule = IneffectiveFormatIgnoreNextRule,
        count = 1,
        code = indoc! {r#"
            <?php

            $result = $foo // @mago-format-ignore-next
                ->bar()
                ->baz();
        "#}
    }
