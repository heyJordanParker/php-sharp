<?php

declare(strict_types=1);

namespace Mago\Tests\Sdk\Unit;

use Closure;
use RuntimeException;

use function count;
use function get_declared_classes;
use function get_declared_interfaces;
use function get_declared_traits;

/**
 * Plays mago's engine for a worker these tests call: answers what it asks through `Mago\Engine\ask()`, and counts the
 * class-likes the interpreter declared as `Mago\Engine\class_count()` does.
 */
final class Mago
{
    /**
     * @var null|Closure(string, string|list<null|bool|int|float|string|list<mixed>>): ?list<null|bool|int|float|string|list<mixed>>
     */
    public static ?Closure $answer = null;

    /**
     * @param string|list<null|bool|int|float|string|list<mixed>> $payload
     *
     * @return null|list<null|bool|int|float|string|list<mixed>>
     */
    public static function ask(string $question, string|array $payload): ?array
    {
        $answer = self::$answer ?? throw new RuntimeException("The worker asked `{$question}` where it asks nothing.");

        return $answer($question, $payload);
    }

    /**
     * How many classes, interfaces, traits and enums PHP has declared, as mago's engine counts its class table.
     */
    public static function classCount(): int
    {
        return count(get_declared_classes()) + count(get_declared_interfaces()) + count(get_declared_traits());
    }
}
