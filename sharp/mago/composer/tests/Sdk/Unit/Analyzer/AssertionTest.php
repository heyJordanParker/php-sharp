<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\Assertion\ArrayKeyAssertion;
use Sharp\Analysis\Analyzer\Assertion\ArrayKeyAssertionKind;
use Sharp\Analysis\Analyzer\Assertion\CountabilityAssertion;
use Sharp\Analysis\Analyzer\Assertion\CountabilityAssertionKind;
use Sharp\Analysis\Analyzer\Assertion\IntegerAssertion;
use Sharp\Analysis\Analyzer\Assertion\IntegerAssertionKind;
use Sharp\Analysis\Analyzer\Assertion\SimpleAssertion;
use Sharp\Analysis\Analyzer\Assertion\SimpleAssertionKind;
use Sharp\Analysis\Analyzer\Assertion\TypeAssertion;
use Sharp\Analysis\Analyzer\Assertion\TypeAssertionKind;
use Sharp\Analysis\Analyzer\Assertion\VariableAssertion;
use Sharp\Analysis\Analyzer\Assertion\VariableAssertionKind;
use Sharp\Analysis\Analyzer\InvocationAssertions;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\ArrayKey;
use Sharp\Analysis\Types\ArrayKeyKind;
use Sharp\ArgumentException;

final class AssertionTest extends TestCase
{
    public function testAssertionVariantsRetainTypedPayloads(): void
    {
        $simple = new SimpleAssertion(SimpleAssertionKind::Truthy);
        $type = new TypeAssertion(TypeAssertionKind::IsType, Type::string());
        $key = new ArrayKeyAssertion(
            ArrayKeyAssertionKind::HasNonnullEntryForKey,
            new ArrayKey(ArrayKeyKind::String, 'name'),
        );
        $integer = new IntegerAssertion(IntegerAssertionKind::IsGreaterThan, -1);
        $length = new IntegerAssertion(IntegerAssertionKind::StringLengthGreaterThanOrEqual, 1);
        $variable = new VariableAssertion(VariableAssertionKind::IsLessThan, '$limit');
        $countability = new CountabilityAssertion(CountabilityAssertionKind::NonEmpty, false);

        self::assertSame(SimpleAssertionKind::Truthy, $simple->kind);
        self::assertSame('string', (string) $type->type);
        self::assertSame('name', $key->key->value);
        self::assertSame(-1, $integer->value);
        self::assertSame(1, $length->value);
        self::assertSame('$limit', $variable->variable);
        self::assertFalse($countability->negatable);
    }

    public function testCountAssertionsRejectNegativeValues(): void
    {
        $this->expectException(ArgumentException::class);

        new IntegerAssertion(IntegerAssertionKind::HasExactCount, -1);
    }

    public function testVariableAssertionsRejectEmptyNames(): void
    {
        $this->expectException(ArgumentException::class);

        new VariableAssertion(VariableAssertionKind::IsGreaterThan, '');
    }

    public function testInvocationAssertionsRetainImmediateAndConditionalFacts(): void
    {
        $string = new TypeAssertion(TypeAssertionKind::IsType, Type::string());
        $assertions = new InvocationAssertions(
            assertions: ['$value' => [$string]],
            ifTrueAssertions: ['$truthy' => [new SimpleAssertion(SimpleAssertionKind::Truthy)]],
            ifFalseAssertions: ['$falsy' => [new SimpleAssertion(SimpleAssertionKind::Falsy)]],
        );

        self::assertSame(['$value' => [$string]], $assertions->assertions);
        self::assertFalse($assertions->isEmpty());
    }

    public function testInvocationAssertionsExposeReceiverTarget(): void
    {
        $string = new TypeAssertion(TypeAssertionKind::IsType, Type::string());
        $assertions = new InvocationAssertions(assertions: [InvocationAssertions::RECEIVER => [$string]]);

        self::assertSame(['$this' => [$string]], $assertions->assertions);
    }

    public function testInvocationAssertionsRejectEmptyFactLists(): void
    {
        $this->expectException(ArgumentException::class);

        new InvocationAssertions(assertions: ['$value' => []]);
    }
}
