<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use Sharp\Analysis\TypeCodec;
use Sharp\Analysis\ValueReader;
use Sharp\Analysis\ValueWriter;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ArrayKey;
use Sharp\Analysis\Types\ArrayKeyKind;
use Sharp\Analysis\Types\CallableType;
use Sharp\Analysis\Types\FloatType;
use Sharp\Analysis\Types\FloatTypeKind;
use Sharp\Analysis\Types\FunctionLikeIdentifier;
use Sharp\Analysis\Types\FunctionLikeKind;
use Sharp\Analysis\Types\GenericParent;
use Sharp\Analysis\Types\GenericParentKind;
use Sharp\Analysis\Types\IntegerType;
use Sharp\Analysis\Types\IntegerTypeKind;
use Sharp\Analysis\Types\KeyedArrayType;
use Sharp\Analysis\Types\ListElement;
use Sharp\Analysis\Types\ListType;
use Sharp\Analysis\Types\NamedObjectType;
use Sharp\Analysis\Types\StringCasing;
use Sharp\Analysis\Types\StringLiteralKind;
use Sharp\Analysis\Types\StringType;
use Sharp\ArgumentException;

final class TypeConstructionTest extends TestCase
{
    public function testCallableParameterClosureThisTypeDecodesFromSnapshot(): void
    {
        $writer = new ValueWriter();
        $writer->writeU32(0);
        $writer->writeU16(0);
        $writer->writeLength(1);
        $writer->writeU8(2);
        $writer->writeU8(1);
        $writer->writeBoolean(false);
        $writer->writeBoolean(true);
        $writer->writeLength(1);
        $writer->writeBoolean(true);
        $writer->writeBytes('$callback');
        $writer->writeBoolean(false);
        $writer->writeBoolean(true);
        $writer->writeU32(1);
        $writer->writeU16(0);
        $writer->writeLength(1);
        $writer->writeU8(4);
        $writer->writeU8(2);
        $writer->writeBytes('ClosureCommand');
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeBoolean(false);
        $writer->writeLength(0);

        $decoded = TypeCodec::readComplete(new ValueReader($writer->finish()));
        $callable = $decoded->atomicTypes[0];
        self::assertInstanceOf(CallableType::class, $callable);
        self::assertNotNull($callable->signature);
        self::assertSame('ClosureCommand', (string) $callable->signature->parameters[0]->closureThisType);
    }

    public function testInvalidStructuredTypesFailBeforeEncoding(): void
    {
        $invalid = [
            static fn(): object => new IntegerType(IntegerTypeKind::Literal),
            static fn(): object => new IntegerType(IntegerTypeKind::Range, 2, 1),
            static fn(): object => new IntegerType(IntegerTypeKind::General, 0),
            static fn(): object => new FloatType(FloatTypeKind::Literal),
            static fn(): object => new FloatType(FloatTypeKind::General, 1.0),
            static fn(): object => new StringType(
                StringLiteralKind::Value,
                null,
                false,
                false,
                false,
                false,
                StringCasing::Unspecified,
            ),
            static fn(): object => new ArrayKey(ArrayKeyKind::Integer, '1'),
            static fn(): object => new ArrayKey(ArrayKeyKind::ClassLikeConstant, 'Example', ''),
            static fn(): object => new CallableType(null, null),
            static fn(): object => new KeyedArrayType(null, Type::int(), null, false),
            static fn(): object => new ListElement(-1, false, Type::mixed()),
            static fn(): object => new ListType(Type::mixed(), null, -1, false),
            static fn(): object => new NamedObjectType('', null, null, false, false, null, false),
            static fn(): object => new FunctionLikeIdentifier(FunctionLikeKind::Method, 'run'),
            static fn(): object => new FunctionLikeIdentifier(FunctionLikeKind::Function, 'run', 'Example'),
            // Only a method carries its class's rule, and a PHP# class keys its methods by their declared names.
            static fn(): object => new FunctionLikeIdentifier(FunctionLikeKind::Function, 'run', exactNames: true),
            static fn(): object => new FunctionLikeIdentifier(FunctionLikeKind::Method, 'run', 'Example', sharp: true),
            static fn(): object => new GenericParent(GenericParentKind::ClassLike, ''),
            static fn(): object => new GenericParent(GenericParentKind::ClassLike, 'Example', 'run'),
            static fn(): object => new GenericParent(GenericParentKind::FunctionLike, 'run'),
            static fn(): object => new GenericParent(GenericParentKind::FunctionLike, 'Example', ''),
        ];

        foreach ($invalid as $construct) {
            try {
                $construct();
                self::fail('Invalid structured type construction should throw.');
            } catch (ArgumentException $exception) {
                self::assertNotSame('', $exception->getMessage());
            }
        }
    }

    public function testGlobalFunctionGenericParentAllowsAnEmptyClassComponent(): void
    {
        $parent = new GenericParent(GenericParentKind::FunctionLike, '', 'run');

        self::assertSame('', $parent->name);
        self::assertSame('run', $parent->member);
    }
}
