use indoc::indoc;
use mago_linter::rule::UseSpecificAssertionsRule;

use crate::harness::test_lint_failure;
use crate::harness::test_lint_success;

    test_lint_success! {
        name = specific_assertions_not_flagged,
        rule = UseSpecificAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertNull($value);
                    $this->assertTrue($flag);
                    $this->assertFalse($condition);
                }
            }
        "}
    }

    test_lint_success! {
        name = non_null_bool_literals_not_flagged,
        rule = UseSpecificAssertionsRule,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(42, $value);
                    self::assertSame('foo', $bar);
                }
            }
        "}
    }

    test_lint_success! {
        name = variable_comparisons_not_flagged,
        rule = UseSpecificAssertionsRule,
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

    test_lint_failure! {
        name = assert_equals_null_first_position,
        rule = UseSpecificAssertionsRule,
        count = 1,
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

    test_lint_failure! {
        name = assert_equals_null_second_position,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    self::assertEquals($value, null);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_same_null,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    static::assertSame(null, $value);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_not_equals_null,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertNotEquals(null, $value);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_not_same_null,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    self::assertNotSame($value, null);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_equals_true,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(true, $flag);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_same_true_second_position,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    self::assertSame($result, true);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_equals_false,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(false, $flag);
                }
            }
        "}
    }

    test_lint_failure! {
        name = assert_same_false,
        rule = UseSpecificAssertionsRule,
        count = 1,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    static::assertSame(false, $value);
                }
            }
        "}
    }

    test_lint_failure! {
        name = multiple_specific_assertions,
        rule = UseSpecificAssertionsRule,
        count = 3,
        code = indoc! {r"
            <?php

            use PHPUnit\Framework\TestCase;

            final class Test extends TestCase
            {
                public function testFoo(): void
                {
                    $this->assertEquals(null, $a);
                    self::assertSame(true, $b);
                    static::assertEquals(false, $c);
                }
            }
        "}
    }
