<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use ArrayObject;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\Metadata\AttributeArgumentMetadata;
use Sharp\Analysis\Analyzer\Metadata\AttributeMetadata;
use Sharp\Analysis\Analyzer\Metadata\ConstantExpression;
use Sharp\Analysis\Analyzer\Metadata\ConstantExpressionKind;
use Sharp\Analysis\SourceLocation;
use Sharp\Analysis\Span;
use Sharp\Analysis\Type;

use const PHP_INT_MAX;
use Sharp\InvalidOperationException;

final class AttributeMetadataTest extends TestCase
{
    public function testArgumentsCanBeReadByPositionOrName(): void
    {
        $location = new SourceLocation('example.php', new Span(10, 20));
        $positional = new AttributeArgumentMetadata(
            null,
            $location,
            null,
            $location,
            Type::literalString('provider'),
            null,
        );
        $named = new AttributeArgumentMetadata('enabled', $location, $location, $location, Type::false(), null);
        $attribute = new AttributeMetadata('Example', $location, [$positional, $named]);

        self::assertSame($positional, $attribute->argument(0, 'methodName'));
        self::assertSame($named, $attribute->argument(1, 'enabled'));
        self::assertNull($attribute->argument(1));
        self::assertSame($positional, $attribute->argument(0, 'missing'));
        self::assertNull($attribute->argument(1, 'missing'));
    }

    public function testArgumentsEvaluateAsPhpReflectionDoes(): void
    {
        $location = new SourceLocation('example.php', new Span(10, 20));
        $list = new ConstantExpression(ConstantExpressionKind::Array, items: [
            [null, self::literal('first')],
            [self::literal('1'), self::literal(1.5)],
            [new ConstantExpression(ConstantExpressionKind::Constant, 'PHP_INT_MAX'), self::literal(null)],
        ]);
        $nested = new ConstantExpression(ConstantExpressionKind::New, ArrayObject::class, arguments: [
            [null, new ConstantExpression(ConstantExpressionKind::Array, items: [[null, self::literal(true)]])],
        ]);
        $attribute = new AttributeMetadata(ArrayObject::class, $location, [
            new AttributeArgumentMetadata(null, $location, null, $location, null, $list),
            new AttributeArgumentMetadata(
                'flags',
                $location,
                $location,
                $location,
                null,
                new ConstantExpression(ConstantExpressionKind::ClassConstant, ArrayObject::class, 'ARRAY_AS_PROPS'),
            ),
            new AttributeArgumentMetadata(
                'iteratorClass',
                $location,
                $location,
                $location,
                null,
                new ConstantExpression(ConstantExpressionKind::ClassName, 'ArrayIterator'),
            ),
        ]);

        self::assertSame(
            [
                ['first', 1 => 1.5, PHP_INT_MAX => null],
                'flags' => ArrayObject::ARRAY_AS_PROPS,
                'iteratorClass' => 'ArrayIterator',
            ],
            $attribute->evaluateArguments(),
        );
        self::assertEquals(new ArrayObject([true]), $nested->evaluate());

        $instance = $attribute->newInstance();
        self::assertInstanceOf(ArrayObject::class, $instance);
        self::assertSame(ArrayObject::ARRAY_AS_PROPS, $instance->getFlags());
        self::assertSame('ArrayIterator', $instance->getIteratorClass());
    }

    public function testUnsupportedExpressionsAndPlaceholdersFailLoudly(): void
    {
        $location = new SourceLocation('example.php', new Span(10, 20));
        $unsupported = new AttributeMetadata('Example', $location, [
            new AttributeArgumentMetadata(
                null,
                $location,
                null,
                $location,
                null,
                new ConstantExpression(ConstantExpressionKind::Unsupported, location: $location),
            ),
        ]);
        $placeholder = new AttributeMetadata('Example', $location, [
            new AttributeArgumentMetadata(null, $location, null, null, null, null),
        ]);

        self::assertThrows($unsupported->evaluateArguments(...), 'not a constant expression Mago evaluates');
        self::assertThrows($placeholder->evaluateArguments(...), 'is a placeholder');
    }

    /**
     * The host's issue carries the argument's location, which Mago prints as `file:line`, so the message names none:
     * a byte offset reads as a position nobody can find.
     */
    public function testAnUnsupportedExpressionSaysSoWithoutItsOffset(): void
    {
        $location = new SourceLocation('app/Shop/NotFoundException.sharp', new Span(141, 152));
        $unsupported = new ConstantExpression(ConstantExpressionKind::Unsupported, location: $location);

        try {
            $unsupported->evaluate();
        } catch (InvalidOperationException $exception) {
            self::assertSame('The expression is not a constant expression Mago evaluates.', $exception->getMessage());

            return;
        }

        self::fail('An unsupported expression evaluates to nothing.');
    }

    private static function literal(bool|int|float|string|null $value): ConstantExpression
    {
        return new ConstantExpression(ConstantExpressionKind::Literal, $value);
    }

    /** @param callable(): mixed $callback */
    private static function assertThrows(callable $callback, string $message): void
    {
        try {
            $callback();
        } catch (InvalidOperationException $exception) {
            self::assertStringContainsString($message, $exception->getMessage());

            return;
        }

        self::fail("Expected an exception containing `{$message}`.");
    }
}
