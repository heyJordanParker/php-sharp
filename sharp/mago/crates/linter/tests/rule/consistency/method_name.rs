use indoc::indoc;
use mago_linter::rule::MethodNameRule;
use mago_linter::settings::Settings;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = camel_case_method,
        rule = MethodNameRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function getName(): void {}
                public function setName(): void {}
            }
        "}
    }

    test_lint_success! {
        name = magic_methods_excluded,
        rule = MethodNameRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function __construct() {}
                public function __destruct() {}
                public function __toString(): string { return ''; }
                public function __get($name) {}
                public function __set($name, $value) {}
            }
        "}
    }

    test_lint_failure! {
        name = pascal_case_method,
        rule = MethodNameRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function GetName(): void {}
            }
        "}
    }

    test_lint_failure! {
        name = snake_case_method_when_camel_required,
        rule = MethodNameRule,
        code = indoc! {r"
            <?php

            class Foo {
                public function get_name(): void {}
            }
        "}
    }

    test_lint_success! {
        name = snake_case_when_configured,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.camel = false,
        code = indoc! {r"
            <?php

            class Foo {
                public function get_name(): void {}
            }
        "}
    }

    test_lint_failure! {
        name = camel_case_when_snake_required,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.camel = false,
        code = indoc! {r"
            <?php

            class Foo {
                public function getName(): void {}
            }
        "}
    }

    test_lint_success! {
        name = either_camel_or_snake,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.either = true,
        code = indoc! {r"
            <?php

            class Foo {
                public function getName(): void {}
                public function get_name(): void {}
            }
        "}
    }

    test_lint_failure! {
        name = neither_camel_nor_snake,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.either = true,
        code = indoc! {r"
            <?php

            class Foo {
                public function Get_Name(): void {}
            }
        "}
    }

    test_lint_success! {
        name = test_method_snake_case,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.use_snake_case_for_tests = true,
        code = indoc! {r"
            <?php

            class FooTest {
                public function test_something_works(): void {}
                public function test_another_thing(): void {}
                public function getName(): void {}
            }
        "}
    }

    test_lint_failure! {
        name = test_method_camel_case_when_snake_required,
        rule = MethodNameRule,
        settings = |s: &mut Settings| s.rules.method_name.config.use_snake_case_for_tests = true,
        code = indoc! {r"
            <?php

            class FooTest {
                public function testSomethingWorks(): void {}
            }
        "}
    }

    test_lint_failure! {
        name = multiple_bad_methods,
        rule = MethodNameRule,
        count = 2,
        code = indoc! {r"
            <?php

            class Foo {
                public function GetName(): void {}
                public function Set_Name(): void {}
            }
        "}
    }
