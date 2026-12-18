<?php

declare(strict_types=1);

namespace Sharp\Analysis\Tests\Unit\Analyzer;

use PHPUnit\Framework\TestCase;
use Sharp\Analysis\Analyzer\EffectiveCallableSignature;
use Sharp\Analysis\Type;
use Sharp\Analysis\Types\CallableParameter;
use Sharp\ArgumentException;

final class EffectiveCallableSignatureTest extends TestCase
{
    public function testValidSignatureRetainsItsContract(): void
    {
        $closureThisType = Type::namedObject('ClosureCommand');
        $parameter = new CallableParameter(
            '$value',
            Type::string(),
            $closureThisType,
            byReference: true,
            hasDefault: true,
        );
        $signature = new EffectiveCallableSignature([$parameter], false, 'Subject::knownMethod');

        self::assertSame([$parameter], $signature->parameters);
        self::assertSame($closureThisType, $parameter->closureThisType);
        self::assertFalse($signature->allowsNamedArguments);
        self::assertSame('Subject::knownMethod', $signature->displayName);
    }

    public function testEmptyDisplayNameIsRejected(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('display name cannot be empty');

        new EffectiveCallableSignature([], displayName: '');
    }

    public function testCallableParameterRejectsInvalidVariableName(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('must be a valid PHP variable name');

        new CallableParameter('$');
    }

    public function testDuplicateParameterNameIsRejected(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('is duplicated');

        new EffectiveCallableSignature([new CallableParameter('$value'), new CallableParameter('$value')]);
    }

    public function testVariadicParameterMustBeLast(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('must be last');

        new EffectiveCallableSignature([
            new CallableParameter('$values', variadic: true),
            new CallableParameter('$next'),
        ]);
    }

    public function testRequiredParameterCannotFollowOptionalParameter(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('cannot follow an optional one');

        new EffectiveCallableSignature([
            new CallableParameter('$optional', hasDefault: true),
            new CallableParameter('$required'),
        ]);
    }

    public function testVariadicParameterCannotHaveDefault(): void
    {
        $this->expectException(ArgumentException::class);
        $this->expectExceptionMessage('cannot have a default');

        new EffectiveCallableSignature([new CallableParameter('$values', variadic: true, hasDefault: true)]);
    }
}
