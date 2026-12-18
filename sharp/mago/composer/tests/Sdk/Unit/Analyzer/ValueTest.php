<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\AttributedEntryPoint;
use Sharp\Analysis\Analyzer\ClassLikeTarget;
use Sharp\Analysis\Analyzer\ClassTarget;
use Sharp\Analysis\Analyzer\FunctionTarget;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PropertyTarget;
use Sharp\Analysis\Analyzer\PropertyType;
use Sharp\Analysis\Span;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ClassLikeStringType;
use Sharp\Analysis\Types\ClassLikeStringVariant;
use Sharp\Analysis\Types\FunctionLikeIdentifier;
use Sharp\Analysis\Types\FunctionLikeKind;
use Sharp\Analysis\Types\ScalarType;
use Sharp\Analysis\Types\ScalarTypeKind;
use Sharp\ArgumentException;

final class ValueTest extends TestCase
{
    public function testInvalidSpanIsRejected(): void
    {
        $this->expectException(ArgumentException::class);

        new Span(2, 1);
    }

    public function testAnalyzerValuesRetainTheirData(): void
    {
        $plugin = new PluginDefinition('demo', 'Demo', 'Demo analyzer plugin.', ['example']);

        self::assertSame(['example'], $plugin->aliases);
        self::assertSame('demo', FunctionTarget::exact('demo')->value);
        self::assertSame('Model', ClassTarget::exact('Model')->className);
        self::assertSame('FrameworkTestCase', ClassLikeTarget::descendantsOf('FrameworkTestCase')->ancestor);
        self::assertSame('*', ClassTarget::any()->className);
        self::assertSame('*', MethodTarget::anyClass('create')->className);
        self::assertSame('*', PropertyTarget::allProperties('Model')->property);
        $entryPoint = new AttributedEntryPoint('FrameworkTestCase', 'FrameworkTest');
        self::assertSame('FrameworkTestCase', $entryPoint->target->className);
        self::assertSame('FrameworkTest', $entryPoint->attribute);

        $method = new FunctionLikeIdentifier(FunctionLikeKind::Method, 'run', 'Job');
        self::assertTrue($method->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'RUN', 'job')));
        self::assertFalse($method->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'stop', 'Job')));

        $property = new PropertyType(Type::string(), Type::int());
        self::assertSame('string', (string) $property->readType);
        self::assertSame('int', (string) $property->writeType);
    }

    /**
     * A method of a class with exact names is found only as declared, and a PHP# class only by its exact name, spec
     * section 24: `Box::total` and `Box::Total` are two methods, as the host answers each identifier's rule, and an
     * identifier a plugin builds is compared by that rule.
     */
    public function testAMethodOfAClassWithExactNamesEqualsOnlyItsDeclaredName(): void
    {
        $total = new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'Demo\Box', true, true);

        self::assertTrue($total->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'Demo\Box')));
        self::assertFalse($total->equals(
            new FunctionLikeIdentifier(FunctionLikeKind::Method, 'Total', 'Demo\Box', true, true),
        ));
        self::assertFalse(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'Total', 'Demo\Box')->equals($total));
        self::assertFalse($total->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'Demo\BOX')));

        $synced = new FunctionLikeIdentifier(FunctionLikeKind::Method, 'syncedId', 'Room', exactNames: true);
        self::assertTrue($synced->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'syncedId', 'room')));
        self::assertFalse($synced->equals(new FunctionLikeIdentifier(FunctionLikeKind::Method, 'syncedid', 'Room')));
    }

    public function testOnlyAMethodCarriesItsClassRule(): void
    {
        $this->expectException(ArgumentException::class);

        new FunctionLikeIdentifier(FunctionLikeKind::Function, 'total', exactNames: true);
    }

    public function testAPhpSharpClassHasExactNames(): void
    {
        $this->expectException(ArgumentException::class);

        new FunctionLikeIdentifier(FunctionLikeKind::Method, 'total', 'Demo\Box', sharp: true);
    }

    public function testPropertyTypeRequiresAtLeastOneAccessType(): void
    {
        $this->expectException(ArgumentException::class);

        new PropertyType();
    }

    public function testPropertyTargetRejectsDollarPrefixedNames(): void
    {
        $this->expectException(ArgumentException::class);

        PropertyTarget::exact('Model', '$name');
    }

    public function testClassTargetRejectsEmbeddedWildcards(): void
    {
        $this->expectException(ArgumentException::class);

        new ClassTarget('App\\*\\Model');
    }

    public function testClassLikeTargetRejectsInvalidAncestors(): void
    {
        $this->expectException(ArgumentException::class);

        ClassLikeTarget::descendantsOf('App\\Invalid-Class');
    }

    public function testAttributedEntryPointRejectsAnEmptyAttribute(): void
    {
        $this->expectException(ArgumentException::class);

        new AttributedEntryPoint('FrameworkTestCase', '');
    }

    public function testTypeFactoriesBuildExpectedTypes(): void
    {
        self::assertSame('Box<string>', (string) Type::namedObject('Box', Type::string()));
        self::assertSame('string|null', (string) Type::union(Type::string(), Type::null()));
        self::assertSame('non-negative-int', (string) Type::nonNegativeInt());
        self::assertSame('non-empty-string', (string) Type::nonEmptyString());
        self::assertSame('int(-42)', (string) Type::literalInt(-42));
    }

    public function testLiteralValuesCanBeReadWithoutInspectingAtomicTypes(): void
    {
        $classString = Type::fromAtomics(
            new ScalarType(
                ScalarTypeKind::ClassLikeString,
                new ClassLikeStringType(ClassLikeStringVariant::Literal, literal: 'App\\Example'),
            ),
        );

        self::assertSame(-42, Type::literalInt(-42)->literalIntValue);
        self::assertSame('value', Type::literalString('value')->literalStringValue);
        self::assertTrue(Type::true()->literalBoolValue);
        self::assertFalse(Type::false()->literalBoolValue);
        self::assertSame('App\\Example', $classString->literalStringValue);
        self::assertSame('App\\Example', $classString->literalClassStringValue);
        self::assertNull(Type::literalString('App\\Example')->literalClassStringValue);
        self::assertNull(Type::string()->literalStringValue);
        self::assertNull(Type::bool()->literalBoolValue);
    }
}
