--TEST--
PHP# throws ArithmeticError on overflow in code that runs hot, in each mode the suite runs it
--FILE--
<?php

namespace Demo;

final class PhpOverflow
{
    public static function add(int $a, int $b) { return $a + $b; }
    public static function preInc(int $a) { $x = $a; return ++$x; }
}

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

foreach ([
    ['add', [1, 2], [PHP_INT_MAX, 1]],
    ['sub', [1, 2], [PHP_INT_MIN, 1]],
    ['mul', [3, 4], [PHP_INT_MAX, 2]],
    ['negate', [5], [PHP_INT_MIN]],
    ['addAssign', [1, 2], [PHP_INT_MAX, 1]],
    ['subAssign', [1, 2], [PHP_INT_MIN, 1]],
    ['mulAssign', [3, 4], [PHP_INT_MAX, 2]],
    ['preInc', [1], [PHP_INT_MAX]],
    ['postInc', [1], [PHP_INT_MAX]],
    ['postIncValue', [1], [PHP_INT_MAX]],
    ['preDec', [1], [PHP_INT_MIN]],
    ['postDec', [1], [PHP_INT_MIN]],
    ['postDecValue', [1], [PHP_INT_MIN]],
] as [$method, $warm, $overflow]) {
    for ($i = 0; $i < 100; $i++) {
        Overflow::$method(...$warm);
    }
    echo $method, ' ', Overflow::$method(...$warm), "\n";
    attempt(fn () => Overflow::$method(...$overflow));
}

for ($i = 0; $i < 100; $i++) {
    Overflow::incProperty(new Cell(1));
    Overflow::addProperty(new Cell(1), 2);
    Overflow::incLoose(new LooseCounter(1));
    Overflow::addLoose(new LooseCounter(1), 2);
    Overflow::incAfterCall(1);
    Overflow::addAfterCall(1, 2);
    Overflow::sumAfterCall(1, 2);
}
attempt(fn () => Overflow::incProperty(new Cell(PHP_INT_MAX)));
attempt(fn () => Overflow::addProperty(new Cell(PHP_INT_MAX), 1));
attempt(fn () => Overflow::incLoose(new LooseCounter(PHP_INT_MAX)));
attempt(fn () => Overflow::addLoose(new LooseCounter(PHP_INT_MAX), 1));
attempt(fn () => Overflow::incAfterCall(PHP_INT_MAX));
attempt(fn () => Overflow::addAfterCall(PHP_INT_MAX, 1));
attempt(fn () => Overflow::sumAfterCall(PHP_INT_MAX, 1));

$held = new Cell(PHP_INT_MAX);
$reference = &$held->value;
attempt(fn () => Overflow::addProperty($held, 1));
attempt(fn () => Overflow::incProperty($held));
var_dump($held->value);

foreach ([
    'add' => [1, fn ($x) => Overflow::add($x, $x)],
    'mul' => [1, fn ($x) => Overflow::mul($x, 3)],
    'preInc' => [PHP_INT_MAX - 300, fn ($x) => Overflow::preInc($x)],
    'postDec' => [PHP_INT_MIN + 300, fn ($x) => Overflow::postDec($x)],
    'incAfterCall' => [PHP_INT_MAX - 300, fn ($x) => Overflow::incAfterCall($x)],
    'addAfterCall' => [PHP_INT_MAX - 300, fn ($x) => Overflow::addAfterCall($x, 1)],
    'sumAfterCall' => [PHP_INT_MAX - 300, fn ($x) => Overflow::sumAfterCall($x, 1)],
] as $method => [$x, $step]) {
    try {
        while (true) {
            $x = $step($x);
        }
    } catch (\ArithmeticError $e) {
        echo $method, ' loop stopped at ', $x, ' on line ', $e->getLine(), "\n";
    }
}

foreach ([
    'incProperty' => [new Cell(PHP_INT_MAX - 300), fn ($counter) => Overflow::incProperty($counter)],
    'addProperty' => [new Cell(PHP_INT_MAX - 300), fn ($counter) => Overflow::addProperty($counter, 1)],
    'incLoose' => [new LooseCounter(PHP_INT_MAX - 300), fn ($counter) => Overflow::incLoose($counter)],
    'addLoose' => [new LooseCounter(PHP_INT_MAX - 300), fn ($counter) => Overflow::addLoose($counter, 1)],
] as $method => [$counter, $step]) {
    try {
        while (true) {
            $step($counter);
        }
    } catch (\ArithmeticError $e) {
        echo $method, ' loop stopped at ', $counter->value, ' on line ', $e->getLine(), "\n";
    }
}

for ($i = 0; $i < 100; $i++) {
    PhpOverflow::add(1, 2);
    PhpOverflow::preInc(1);
}
attempt(fn () => PhpOverflow::add(PHP_INT_MAX, 1));
attempt(fn () => PhpOverflow::preInc(PHP_INT_MAX));

final class Kept
{
    public function __destruct()
    {
        echo "Kept destroyed\n";
    }
}

function leaveInSecondSlot($a, $value) { return $value; }
function leaveInThirdSlot($a, $b, $value) { return $value; }

$kept = new Kept();

leaveInThirdSlot(1, 2, $kept);
try {
    Overflow::add(PHP_INT_MAX, 1);
} catch (\ArithmeticError $e) {
    echo 'add: ', $e->getMessage(), "\n";
}

leaveInThirdSlot(1, 2, $kept);
try {
    Overflow::mul(PHP_INT_MAX, 2);
} catch (\ArithmeticError $e) {
    echo 'mul: ', $e->getMessage(), "\n";
}

leaveInThirdSlot(1, 2, $kept);
try {
    Overflow::preInc(PHP_INT_MAX);
} catch (\ArithmeticError $e) {
    echo 'preInc: ', $e->getMessage(), "\n";
}

Overflow::decLoose(new LooseCounter(1));
$loose = new LooseCounter(PHP_INT_MIN);
leaveInSecondSlot(1, $kept);
try {
    Overflow::decLoose($loose);
} catch (\ArithmeticError $e) {
    echo 'decLoose: ', $e->getMessage(), "\n";
}

echo "Kept alive\n";
unset($kept);

// The JIT compiled every PHP# operator itself, with no call to a VM handler. Only a debug build counts the calls.
var_dump(opcache_get_status()['jit']['sharp_operator_vm_calls'] ?? []);
--EXPECT--
add 3
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 7
sub -1
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 12
mul 12
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 17
negate -5
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 22
addAssign 3
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 48
subAssign -1
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 55
mulAssign 12
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 62
preInc 2
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 69
postInc 2
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 75
postIncValue 1
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 82
preDec 0
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 88
postDec 0
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 94
postDecValue 1
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 101
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 106
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 117
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 128
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 134
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 142
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 149
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 157
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 117
Sharp\OverflowException: Integer overflow in Overflow.sharp on line 106
int(9223372036854775807)
add loop stopped at 4611686018427387904 on line 7
mul loop stopped at 4052555153018976267 on line 17
preInc loop stopped at 9223372036854775807 on line 69
postDec loop stopped at -9223372036854775808 on line 94
incAfterCall loop stopped at 9223372036854775807 on line 142
addAfterCall loop stopped at 9223372036854775807 on line 149
sumAfterCall loop stopped at 9223372036854775807 on line 157
incProperty loop stopped at 9223372036854775807 on line 106
addProperty loop stopped at 9223372036854775807 on line 117
incLoose loop stopped at 9223372036854775807 on line 128
addLoose loop stopped at 9223372036854775807 on line 134
float(9.223372036854776E+18)
float(9.223372036854776E+18)
add: Integer overflow
mul: Integer overflow
preInc: Integer overflow
decLoose: Integer overflow
Kept alive
Kept destroyed
array(0) {
}
