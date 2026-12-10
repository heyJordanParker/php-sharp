use indoc::indoc;
use mago_linter::rule::StrictAssertionsRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = variable_comparison_not_flagged,
        rule = StrictAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals($expected, $actual);
                }
            }
        "}
    }

    test_lint_success! {
        name = method_call_not_flagged,
        rule = StrictAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    self::assertEquals(Money::EUR('100'), $result);
                }
            }
        "}
    }

    test_lint_success! {
        name = static_variable_comparison_not_flagged,
        rule = StrictAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    static::assertNotEquals($obj1, $obj2);
                }
            }
        "}
    }

    test_lint_success! {
        name = null_comparison_not_flagged,
        rule = StrictAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(null, $value);
                }
            }
        "}
    }

    test_lint_success! {
        name = bool_comparison_not_flagged,
        rule = StrictAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(true, $flag);
                    self::assertEquals(false, $other);
                }
            }
        "}
    }

    test_lint_failure! {
        name = integer_literal_flagged,
        rule = StrictAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(42, $result);
                }
            }
        "}
    }

    test_lint_failure! {
        name = string_literal_flagged,
        rule = StrictAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    self::assertEquals('foo', $bar);
                }
            }
        "}
    }

    test_lint_failure! {
        name = float_literal_flagged,
        rule = StrictAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    static::assertEquals(3.14, $value);
                }
            }
        "}
    }

    test_lint_failure! {
        name = literal_in_second_position_flagged,
        rule = StrictAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals($result, 42);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_not_equals_with_literal_flagged,
        rule = StrictAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertNotEquals(42, $value);
                }
            }
        "}
    }

    test_lint_failure! {
        name = multiple_literal_assertions_flagged,
        rule = StrictAssertionsRule,
        count = 3,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(42, $a);
                    self::assertEquals('bar', $b);
                    static::assertNotEquals(1.5, $c);
                }
            }
        "}
    }
