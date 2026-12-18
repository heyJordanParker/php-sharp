<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use Sharp\Analysis\ValueReader;
use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\DerivedType;
use Sharp\Analysis\Types\DerivedTypeKind;
use Sharp\Analysis\Types\ListType;
use Sharp\Analysis\Types\NamedObjectType;
use Sharp\Analysis\Types\TypeFlags;

final class TypeEncodingTest extends TestCase
{
    public function testStructuredTypeUsesCompleteEncoding(): void
    {
        $type = Type::fromAtomic(new ListType(Type::string(), null, null, true))->withFlags(
            new TypeFlags(possiblyUndefined: true),
        );
        $reader = new ValueReader($type->encode());

        self::assertSame(20, $reader->readU8());
        self::assertSame(1 << 4, $reader->readU16());
        self::assertSame(1, $reader->readU32());
        self::assertSame(5, $reader->readU8());
        self::assertSame(1, $reader->readU8());
        self::assertSame(0, $reader->readU16());
        self::assertSame(1, $reader->readU32());
        self::assertSame(1, $reader->readU8());
        self::assertSame(7, $reader->readU8());
        self::assertSame(0, $reader->readU8());
        self::assertSame(0, $reader->readU8());
        self::assertSame(0, $reader->readU8());
        self::assertFalse($reader->readBoolean());
        self::assertFalse($reader->readBoolean());
        self::assertTrue($reader->readBoolean());
        $reader->finish();
    }

    /** PHP#'s `keyof Order`, the type `nameof(Order.total)` has, is a key-of over the class. */
    public function testAMemberNameTypeEncodesAsAKeyOfItsClass(): void
    {
        $order = new NamedObjectType('App\\Order', null, null, false, false, null, false);
        $type = Type::fromAtomic(new DerivedType(DerivedTypeKind::KeyOf, [Type::fromAtomic($order)]));
        $reader = new ValueReader($type->encode());

        self::assertSame(20, $reader->readU8());
        self::assertSame(0, $reader->readU16());
        self::assertSame(1, $reader->readU32());
        self::assertSame(12, $reader->readU8());
        self::assertSame(1, $reader->readU8());
        self::assertSame(0, $reader->readU16());
        self::assertSame(1, $reader->readU32());
        self::assertSame(4, $reader->readU8());
        self::assertSame(2, $reader->readU8());
        self::assertSame('App\\Order', $reader->readBytes());
    }
}
