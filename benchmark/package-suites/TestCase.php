<?php

// Stands for PHPUnit's TestCase, with only what the packages' suites call, so the same suites run on the PHP engine
// and compiled into a native program.

namespace PHPUnit\Framework;

class AssertionFailedError extends \Exception
{
}

abstract class TestCase
{
    protected function setUp(): void
    {
    }

    protected function tearDown(): void
    {
    }

    public function before(): void
    {
        $this->setUp();
    }

    public function after(): void
    {
        $this->tearDown();
    }

    public static function fail(string $message = ''): void
    {
        throw new AssertionFailedError($message);
    }

    public static function assertTrue($value, string $message = ''): void
    {
        if ($value !== true) {
            self::fail('not true: ' . $message);
        }
    }

    public static function assertFalse($value, string $message = ''): void
    {
        if ($value !== false) {
            self::fail('not false: ' . $message);
        }
    }

    public static function assertNotFalse($value, string $message = ''): void
    {
        if ($value === false) {
            self::fail('false: ' . $message);
        }
    }

    public static function assertNull($value, string $message = ''): void
    {
        if ($value !== null) {
            self::fail('not null: ' . $message);
        }
    }

    public static function assertSame($expected, $actual, string $message = ''): void
    {
        if ($expected !== $actual) {
            self::fail('not the same: ' . $message);
        }
    }

    public static function assertEquals($expected, $actual, string $message = ''): void
    {
        if ($expected != $actual) {
            self::fail('not equal: ' . $message);
        }
    }

    public static function assertLessThan($bound, $actual, string $message = ''): void
    {
        if (!($actual < $bound)) {
            self::fail('not less: ' . $message);
        }
    }

    public static function assertContains($needle, iterable $haystack, string $message = ''): void
    {
        foreach ($haystack as $value) {
            if ($value === $needle) {
                return;
            }
        }
        self::fail('not contained: ' . $message);
    }
}
