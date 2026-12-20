<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\TypeComparison;
use Sharp\Analysis\Analyzer\TypeComparisonKind;
use Sharp\Analysis\Type;

final class TypeComparisonTest extends TestCase
{
    public function testFactoriesPreserveTheRequestedRelationship(): void
    {
        $integer = Type::int();
        $string = Type::string();
        $equal = TypeComparison::equal($integer, $string);
        $contained = TypeComparison::containedBy($integer, $string);
        $identical = TypeComparison::canBeIdentical($integer, $string);

        self::assertSame(TypeComparisonKind::Equal, $equal->kind);
        self::assertSame(TypeComparisonKind::ContainedBy, $contained->kind);
        self::assertSame(TypeComparisonKind::CanBeIdentical, $identical->kind);
        self::assertSame($integer, $contained->left);
        self::assertSame($string, $contained->right);
    }

    public function testEachSideEncodesTheSameEveryTime(): void
    {
        $comparison = TypeComparison::equal(Type::array(Type::int(), Type::string()), Type::mixed());

        self::assertSame($comparison->left->encode(), $comparison->left->encode());
        self::assertSame($comparison->right->encode(), $comparison->right->encode());
    }
}
