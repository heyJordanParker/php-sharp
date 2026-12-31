<?php

// Stands for PHPUnit's TestCase, with only what the packages' suites call, so the same suites run on the PHP engine
// and compiled into a native program.

namespace PHPUnit\Framework;

class AssertionFailedError extends \Exception
{
}

class SkippedTest extends \Exception
{
}

/** How many calls a mocked method expects. */
final class Times
{
    public function __construct(public readonly int $count)
    {
    }
}

/** What an argument of a mocked call has to equal. */
final class EqualTo
{
    public function __construct(public readonly mixed $value)
    {
    }
}

final class Expectation
{
    public string $method = '';
    public array $with = [];
    /** The arguments of each call in turn. */
    public array $consecutive = [];
    public mixed $returns = null;
    /** What each call returns in turn. */
    public array $returnsInTurn = [];
    public int $calls = 0;

    public function __construct(public readonly ?int $expected)
    {
    }

    public function method(string $method): self
    {
        $this->method = $method;

        return $this;
    }

    public function with(mixed ...$with): self
    {
        $this->with = $with;

        return $this;
    }

    public function withConsecutive(array ...$consecutive): self
    {
        $this->consecutive = $consecutive;

        return $this;
    }

    public function willReturn(mixed $returns): self
    {
        $this->returns = $returns;

        return $this;
    }

    public function willReturnOnConsecutiveCalls(mixed ...$returns): self
    {
        $this->returnsInTurn = $returns;

        return $this;
    }
}

/** What each mock class of a package's mocks does with a call. */
trait Mocked
{
    private array $expectations = [];

    public function expects(Times $times): Expectation
    {
        $expectation = new Expectation($times->count);
        $this->expectations[] = $expectation;

        return $expectation;
    }

    /** A method with no count of calls expected, as a stub answers it. */
    public function method(string $method): Expectation
    {
        $expectation = new Expectation(null);
        $expectation->method = $method;
        $this->expectations[] = $expectation;

        return $expectation;
    }

    public function verify(): void
    {
        foreach ($this->expectations as $expectation) {
            if ($expectation->expected !== null && $expectation->calls !== $expectation->expected) {
                throw new AssertionFailedError(
                    $expectation->method . '() was called ' . $expectation->calls . ' times, not ' . $expectation->expected,
                );
            }
        }
    }

    /** What a call of the method gives. A call no expectation names gives the default, where the mock has one. */
    private function called(string $method, array $arguments, mixed ...$default): mixed
    {
        foreach ($this->expectations as $expectation) {
            if ($expectation->method !== $method) {
                continue;
            }
            $turn = $expectation->calls++;
            foreach ($expectation->consecutive[$turn] ?? $expectation->with as $place => $wanted) {
                if (($wanted instanceof EqualTo ? $wanted->value : $wanted) != $arguments[$place]) {
                    throw new AssertionFailedError('argument ' . $place . ' of ' . $method . '() is another one');
                }
            }

            return $expectation->returnsInTurn === [] ? $expectation->returns : $expectation->returnsInTurn[$turn];
        }
        if ($default !== []) {
            return $default[0];
        }
        throw new AssertionFailedError($method . '() was not expected');
    }
}

final class MockBuilder
{
    public function __construct(private readonly TestCase $test, private readonly string $class)
    {
    }

    public function getMock(): object
    {
        return $this->test->createMock($this->class);
    }
}

abstract class Assert
{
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

    public static function assertNotContains($needle, iterable $haystack, string $message = ''): void
    {
        foreach ($haystack as $value) {
            if ($value === $needle) {
                self::fail('contained: ' . $message);
            }
        }
    }

    public static function assertInstanceOf(string $class, $actual, string $message = ''): void
    {
        if (!$actual instanceof $class) {
            self::fail('not a ' . $class . ': ' . $message);
        }
    }

    public static function assertCount(int $count, $haystack, string $message = ''): void
    {
        if (count($haystack) !== $count) {
            self::fail('not ' . $count . ' entries: ' . $message);
        }
    }

    public static function assertEmpty($value, string $message = ''): void
    {
        if (!empty($value)) {
            self::fail('not empty: ' . $message);
        }
    }

    public static function assertNotEmpty($value, string $message = ''): void
    {
        if (empty($value)) {
            self::fail('empty: ' . $message);
        }
    }

    public static function assertNotNull($value, string $message = ''): void
    {
        if ($value === null) {
            self::fail('null: ' . $message);
        }
    }

    public static function assertNotSame($expected, $actual, string $message = ''): void
    {
        if ($expected === $actual) {
            self::fail('the same: ' . $message);
        }
    }

    public static function assertNotEquals($expected, $actual, string $message = ''): void
    {
        if ($expected == $actual) {
            self::fail('equal: ' . $message);
        }
    }

    public static function assertGreaterThan($bound, $actual, string $message = ''): void
    {
        if (!($actual > $bound)) {
            self::fail('not greater: ' . $message);
        }
    }

    public static function assertNan($value, string $message = ''): void
    {
        if (!is_nan($value)) {
            self::fail('a number: ' . $message);
        }
    }

    public static function assertArrayHasKey($key, $array, string $message = ''): void
    {
        if (!array_key_exists($key, $array)) {
            self::fail('no key: ' . $message);
        }
    }

    public static function assertStringContainsString(string $needle, string $haystack, string $message = ''): void
    {
        if (!str_contains($haystack, $needle)) {
            self::fail('not in the string: ' . $message);
        }
    }

    public static function assertIsArray($value, string $message = ''): void
    {
        if (!is_array($value)) {
            self::fail('not an array: ' . $message);
        }
    }

    public static function assertEqualsWithDelta($expected, $actual, float $delta, string $message = ''): void
    {
        $number = static fn ($value) => $value instanceof \DateTimeInterface ? $value->getTimestamp() : $value;
        if (abs($number($expected) - $number($actual)) > $delta) {
            self::fail('further apart than ' . $delta . ': ' . $message);
        }
    }
}

abstract class TestCase extends Assert
{
    private ?string $expected = null;
    private ?string $expectedMessage = null;
    private ?int $expectedCode = null;
    private ?string $expectedPattern = null;
    private array $mocks = [];

    public static function setUpBeforeClass(): void
    {
    }

    protected function setUp(): void
    {
    }

    protected function tearDown(): void
    {
    }

    /** Counts an assertion the test made itself, which this shim does not count. */
    public function addToAssertionCount(int $count): void
    {
    }

    public function before(): void
    {
        $this->setUp();
    }

    public function after(): void
    {
        foreach ($this->mocks as $mock) {
            $mock->verify();
        }
        $this->tearDown();
    }

    /** The test returned, which is a failure where it expected to throw. */
    public function returned(): void
    {
        if ($this->expectsThrow()) {
            self::fail('nothing was thrown');
        }
    }

    /** Whether the test expected to throw this. */
    public function threw(\Throwable $error): bool
    {
        if (!$this->expectsThrow() || $error instanceof AssertionFailedError) {
            return false;
        }

        return ($this->expected === null || $error instanceof $this->expected)
            && ($this->expectedMessage === null || str_contains($error->getMessage(), $this->expectedMessage))
            && ($this->expectedPattern === null || preg_match($this->expectedPattern, $error->getMessage()) === 1)
            && ($this->expectedCode === null || $error->getCode() === $this->expectedCode);
    }

    private function expectsThrow(): bool
    {
        return $this->expected !== null || $this->expectedMessage !== null || $this->expectedPattern !== null;
    }

    public function expectException(string $class): void
    {
        $this->expected = $class;
    }

    public function expectExceptionMessage(string $message): void
    {
        $this->expectedMessage = $message;
    }

    public function expectExceptionMessageMatches(string $pattern): void
    {
        $this->expectedPattern = $pattern;
    }

    public function expectExceptionCode(int $code): void
    {
        $this->expectedCode = $code;
    }

    public function createMock(string $class): object
    {
        $mock = \Harness\Mocks::make($class);
        $this->mocks[] = $mock;

        return $mock;
    }

    public function createStub(string $class): object
    {
        return $this->createMock($class);
    }

    public static function markTestSkipped(string $message = ''): void
    {
        throw new SkippedTest($message);
    }

    public function getMockBuilder(string $class): MockBuilder
    {
        return new MockBuilder($this, $class);
    }

    public static function once(): Times
    {
        return new Times(1);
    }

    public static function exactly(int $count): Times
    {
        return new Times($count);
    }

    public function equalTo(mixed $value): EqualTo
    {
        return new EqualTo($value);
    }
}
