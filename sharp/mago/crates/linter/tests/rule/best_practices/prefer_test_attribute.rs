use indoc::indoc;
use mago_linter::rule::PreferTestAttributeRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_fix;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = already_has_test_attribute,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                #[\PHPUnit\Framework\Attributes\Test]
                public function itWorks(): void {}
            }
        "#}
    }

    test_lint_success! {
        name = non_test_method,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function setUp(): void {}
                public function helper(): void {}
            }
        "#}
    }

    test_lint_success! {
        name = method_named_testing,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function testing(): void {}
            }
        "#}
    }

    test_lint_success! {
        name = short_alias_attribute,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            use PHPUnit\Framework\Attributes\Test;

            class FooTest {
                #[Test]
                public function testItWorks(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = camel_case_test_method,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function testSomethingWorks(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = snake_case_test_method,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function test_something_works(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = uppercase_test_prefix,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function TestSomethingWorks(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = bare_test_method,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function test(): void {}
            }
        "#}
    }

    test_lint_failure! {
        name = multiple_test_methods,
        rule = PreferTestAttributeRule,
        count = 2,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function testOne(): void {}
                public function testTwo(): void {}
            }
        "#}
    }

    test_lint_fix! {
        name = the_fix_renames_each_method_by_the_prefix_it_drops,
        rule = PreferTestAttributeRule,
        code = indoc! {r#"
            <?php

            class FooTest {
                public function testSomethingBad(): void {}
                public function TestSomethingBadToo(): void {}
                public function test_something_bad(): void {}
                public function Test_something_worse(): void {}
                public function testX(): void {}
                public function TestY(): void {}
                public function test(): void {}
                public function test_(): void {}
                public function Test_(): void {}
            }
        "#},
        fixed = indoc! {r#"
            <?php

            class FooTest {
                #[\PHPUnit\Framework\Attributes\Test]
                public function somethingBad(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function SomethingBadToo(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function something_bad(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function something_worse(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function x(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function Y(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function test(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function test_(): void {}
                #[\PHPUnit\Framework\Attributes\Test]
                public function Test_(): void {}
            }
        "#}
    }
