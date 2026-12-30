--TEST--
PHP# throws ArithmeticError when int ** int or **= overflows or has a negative exponent, while a float operand and plain PHP give a float
--FILE--
<?php

namespace Demo;

function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (\Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/harness/Overflow.php';
require __DIR__ . '/vendor/autoload.php';

function phpPower(int $a, int $b)
{
    return $a ** $b;
}

function powCases(): void
{
    attempt(fn () => Overflow::power(2, 62));
    attempt(fn () => Overflow::power(2, 63));
    attempt(fn () => Overflow::power(-2, 63));
    attempt(fn () => Overflow::power(-2, 64));
    attempt(fn () => Overflow::maxSquared());
    attempt(fn () => Overflow::powAssign(3037000499));
    attempt(fn () => Overflow::powAssign(3037000500));

    attempt(fn () => Overflow::power(2, -1));
    attempt(fn () => Overflow::power(0, -1));
    attempt(fn () => Overflow::constantNegativePower());
    attempt(fn () => Overflow::zeroNegativePower());
    attempt(fn () => Overflow::inverse(2, -1));
    attempt(fn () => Overflow::half());
    attempt(fn () => Overflow::floatExponent(4, -1.0));
    attempt(fn () => phpPower(2, -1));
    attempt(fn () => 2 ** -1);

    attempt(fn () => Overflow::powProperty(new Cell(3037000499), 2));
    $counter = new Cell(3037000500);
    attempt(fn () => Overflow::powProperty($counter, 2));
    var_dump($counter->value);
    attempt(fn () => Overflow::powLoose(new LooseCounter(3037000500), 2));
    $counter = new Cell(2);
    attempt(fn () => Overflow::powProperty($counter, -1));
    var_dump($counter->value);
    attempt(fn () => Overflow::powLoose(new LooseCounter(2), -1));

    attempt(fn () => Overflow::deadPower(2, 62));
    attempt(fn () => Overflow::deadPower(2, 63));
    attempt(fn () => Overflow::deadPower(2, -1));
    attempt(fn () => Overflow::deadPowAssign(2, -1));
}

powCases();
--EXPECT--
int(4611686018427387904)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 253
int(-9223372036854775808)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 253
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 258
int(9223372030926249001)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 264
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 253
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 253
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 339
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 346
float(0.5)
float(0.5)
float(0.25)
float(0.5)
float(0.5)
int(9223372030926249001)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 310
int(3037000500)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 316
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 310
int(2)
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 316
int(2)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 322
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 322
Sharp\OverflowException: Integer raised to a negative power in Overflow.sharp on line 304
