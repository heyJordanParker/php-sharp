--TEST--
PHP# throws ArithmeticError when + overflows
--FILE--
<?php

function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/vendor/autoload.php';

attempt(fn () => Demo\Overflow::add(PHP_INT_MAX - 1, 1));
attempt(fn () => Demo\Overflow::add(PHP_INT_MAX, 1));
attempt(fn () => Demo\Overflow::add(PHP_INT_MIN, -1));
attempt(fn () => Demo\Overflow::maxPlusOne());
attempt(fn () => Demo\Overflow::literalPlusOne());
attempt(fn () => Demo\Overflow::narrowed(true, 0.5));
attempt(fn () => Demo\Overflow::narrowed(false, 0.5));
attempt(fn () => Demo\Overflow::constantLocal());
attempt(fn () => Demo\Overflow::deadSum(PHP_INT_MAX, 0));
attempt(fn () => Demo\Overflow::deadSum(PHP_INT_MAX, 1));
?>
--EXPECT--
int(9223372036854775807)
ArithmeticError: Integer overflow in Overflow.sharp on line 7
ArithmeticError: Integer overflow in Overflow.sharp on line 7
ArithmeticError: Integer overflow in Overflow.sharp on line 27
ArithmeticError: Integer overflow in Overflow.sharp on line 42
float(6.5)
ArithmeticError: Integer overflow in Overflow.sharp on line 166
ArithmeticError: Integer overflow in Overflow.sharp on line 212
int(9223372036854775807)
ArithmeticError: Integer overflow in Overflow.sharp on line 244
