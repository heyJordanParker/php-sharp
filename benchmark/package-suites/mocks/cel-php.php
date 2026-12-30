<?php

// What cel-php's tests mock and stub: the parts its `CommonExpressionLanguage` and its runtime are built from.

namespace Harness;

use Cel\Extension\ExtensionInterface;
use Cel\Input\InputInterface;
use Cel\Lexer\LexerInterface;
use Cel\Optimizer\Optimization\OptimizationInterface;
use Cel\Optimizer\OptimizerInterface;
use Cel\Parser\ParserInterface;
use Cel\Runtime\RuntimeInterface;
use Cel\Runtime\RuntimeReceipt;
use Cel\Syntax\Expression;
use Cel\Syntax\ExpressionKind;
use Cel\Token\Token;
use Cel\Value\Resolver\ValueResolverInterface;
use Cel\Value\Value;
use PHPUnit\Framework\Mocked;

final class ExtensionMock implements ExtensionInterface
{
    use Mocked;

    public function getFunctions(): array
    {
        return $this->called('getFunctions', [], []);
    }

    public function getBinaryOperatorOverloads(): array
    {
        return $this->called('getBinaryOperatorOverloads', [], []);
    }

    public function getUnaryOperatorOverloads(): array
    {
        return $this->called('getUnaryOperatorOverloads', [], []);
    }

    public function getMessageTypes(): array
    {
        return $this->called('getMessageTypes', [], []);
    }

    public function getValueResolvers(): array
    {
        return $this->called('getValueResolvers', [], []);
    }
}

final class InputMock implements InputInterface
{
    use Mocked;

    public function cursorPosition(): int
    {
        return $this->called('cursorPosition', [], 0);
    }

    public function hasReachedEnd(): bool
    {
        return $this->called('hasReachedEnd', [], false);
    }

    public function isEmpty(): bool
    {
        return $this->called('isEmpty', [], false);
    }

    public function length(): int
    {
        return $this->called('length', [], 0);
    }

    public function sliceInRange(int $from, int $to): string
    {
        return $this->called('sliceInRange', [$from, $to], '');
    }

    public function next(): void
    {
        $this->called('next', [], null);
    }

    public function skip(int $count): void
    {
        $this->called('skip', [$count], null);
    }

    public function consume(int $count): string
    {
        return $this->called('consume', [$count], '');
    }

    public function consumeRemaining(): string
    {
        return $this->called('consumeRemaining', [], '');
    }

    public function consumeUntil(string $search, bool $ignoreCase = false): string
    {
        return $this->called('consumeUntil', [$search, $ignoreCase], '');
    }

    public function consumeThrough(string $search): string
    {
        return $this->called('consumeThrough', [$search], '');
    }

    public function consumeWhiteSpace(): string
    {
        return $this->called('consumeWhiteSpace', [], '');
    }

    public function read(int $count): string
    {
        return $this->called('read', [$count], '');
    }

    public function readAt(int $offset): string
    {
        return $this->called('readAt', [$offset], '');
    }

    public function isAt(string $search, bool $ignoreCase = false): bool
    {
        return $this->called('isAt', [$search, $ignoreCase], false);
    }

    public function peek(int $offset, int $n): string
    {
        return $this->called('peek', [$offset, $n], '');
    }

    public function getHash(): string
    {
        return $this->called('getHash', [], '');
    }
}

final class LexerMock implements LexerInterface
{
    use Mocked;

    public function cursorPosition(): int
    {
        return $this->called('cursorPosition', [], 0);
    }

    public function hasReachedEnd(): bool
    {
        return $this->called('hasReachedEnd', [], false);
    }

    public function getInput(): InputInterface
    {
        return $this->called('getInput', []);
    }

    public function advance(): null|Token
    {
        return $this->called('advance', [], null);
    }
}

final class OptimizationMock implements OptimizationInterface
{
    use Mocked;

    public function apply(Expression $expression): null|Expression
    {
        return $this->called('apply', [$expression], null);
    }
}

final class OptimizerMock implements OptimizerInterface
{
    use Mocked;

    public static function default(): static
    {
        return new self();
    }

    public function addOptimization(OptimizationInterface $optimization): void
    {
        $this->called('addOptimization', [$optimization], null);
    }

    public function optimize(Expression $expression): Expression
    {
        return $this->called('optimize', [$expression]);
    }
}

final class ParserMock implements ParserInterface
{
    use Mocked;

    public static function default(): static
    {
        return new self();
    }

    public function parseString(string $string): Expression
    {
        return $this->called('parseString', [$string]);
    }

    public function parse(InputInterface $input): Expression
    {
        return $this->called('parse', [$input]);
    }

    public function construct(LexerInterface $lexer): Expression
    {
        return $this->called('construct', [$lexer]);
    }
}

final class RuntimeMock implements RuntimeInterface
{
    use Mocked;

    public static function default(): static
    {
        return new self();
    }

    public function register(ExtensionInterface $extension): void
    {
        $this->called('register', [$extension], null);
    }

    public function run(Expression $expression, array $context = []): RuntimeReceipt
    {
        return $this->called('run', [$expression, $context]);
    }
}

final class ValueResolverMock implements ValueResolverInterface
{
    use Mocked;

    public function canResolve(mixed $value): bool
    {
        return $this->called('canResolve', [$value], false);
    }

    public function resolve(mixed $value): Value
    {
        return $this->called('resolve', [$value]);
    }
}

/** A stub alone: no test expects a call of it, and a `readonly` class holds no expectation. */
final readonly class ExpressionStub extends Expression
{
    public function __construct()
    {
    }

    public function getKind(): ExpressionKind
    {
        return ExpressionKind::Literal;
    }

    public function getChildren(): array
    {
        return [];
    }

    public function getSpan(): \Cel\Span\Span
    {
        throw new \LogicException('a stubbed expression has no span');
    }

    public function verify(): void
    {
    }
}

final class Mocks
{
    public static function make(string $class): object
    {
        if ($class === ExtensionInterface::class) {
            return new ExtensionMock();
        }
        if ($class === InputInterface::class) {
            return new InputMock();
        }
        if ($class === LexerInterface::class) {
            return new LexerMock();
        }
        if ($class === OptimizationInterface::class) {
            return new OptimizationMock();
        }
        if ($class === OptimizerInterface::class) {
            return new OptimizerMock();
        }
        if ($class === ParserInterface::class) {
            return new ParserMock();
        }
        if ($class === RuntimeInterface::class) {
            return new RuntimeMock();
        }
        if ($class === ValueResolverInterface::class) {
            return new ValueResolverMock();
        }
        if ($class === Expression::class) {
            return new ExpressionStub();
        }
        throw new \LogicException('no mock of ' . $class);
    }
}

namespace Symfony\Component\Cache\Adapter;

/** symfony/cache is what the tests alone require, so the cache they give the package is this one, on both sides. */
final class ArrayAdapter
{
}

namespace Symfony\Component\Cache;

use Psr\SimpleCache\CacheInterface;
use Symfony\Component\Cache\Adapter\ArrayAdapter;

/** Holds each value as its serialized text, as the adapter's own default does, until its time to live is over. */
final class Psr16Cache implements CacheInterface
{
    private array $held = [];

    public function __construct(ArrayAdapter $adapter)
    {
    }

    public function get(string $key, mixed $default = null): mixed
    {
        return $this->has($key) ? unserialize($this->held[$key][0]) : $default;
    }

    public function set(string $key, mixed $value, null|int|\DateInterval $ttl = null): bool
    {
        $this->held[$key] = [serialize($value), is_int($ttl) ? time() + $ttl : null];

        return true;
    }

    public function delete(string $key): bool
    {
        unset($this->held[$key]);

        return true;
    }

    public function clear(): bool
    {
        $this->held = [];

        return true;
    }

    public function getMultiple(iterable $keys, mixed $default = null): iterable
    {
        $found = [];
        foreach ($keys as $key) {
            $found[$key] = $this->get($key, $default);
        }

        return $found;
    }

    public function setMultiple(iterable $values, null|int|\DateInterval $ttl = null): bool
    {
        foreach ($values as $key => $value) {
            $this->set($key, $value, $ttl);
        }

        return true;
    }

    public function deleteMultiple(iterable $keys): bool
    {
        foreach ($keys as $key) {
            $this->delete($key);
        }

        return true;
    }

    public function has(string $key): bool
    {
        if (!isset($this->held[$key])) {
            return false;
        }
        $until = $this->held[$key][1];

        return $until === null || $until > time();
    }
}
