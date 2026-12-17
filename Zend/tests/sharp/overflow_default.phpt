--TEST--
PHP# throws ArithmeticError when a parameter default or a field's initial value overflows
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

attempt(fn () => Demo\Overflow::withDefault(5));
attempt(fn () => Demo\Overflow::withDefault());
echo (new ReflectionMethod(Demo\Overflow::class, 'withDefault'))->getParameters()[0], "\n";
attempt(fn () => new Demo\Overflow());
?>
--EXPECT--
int(5)
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 121
Parameter #0 [ <optional> int $a = \Sharp\Int::MAX + 1 ]
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 281
