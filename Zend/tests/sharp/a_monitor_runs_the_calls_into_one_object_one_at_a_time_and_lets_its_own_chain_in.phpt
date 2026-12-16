--TEST--
The driver lets one call chain into an object at a time, makes the others wait for its turn, and lets the chain that holds it enter again
--FILE--
<?php

final class Slot
{
}

function enter(Slot $slot): Generator
{
    yield [3, $slot];
}

function leave(Slot $slot): Generator
{
    yield [4, $slot];
}

function inner(Slot $slot, string $name): Generator
{
    yield [3, $slot];
    try {
        echo "$name inner\n";
    } finally {
        yield [4, $slot];
    }
}

function call(Slot $slot, string $name, int $milliseconds): Generator
{
    yield [3, $slot];
    try {
        echo "$name enters\n";
        yield "sleep\n$milliseconds";
        yield from inner($slot, $name);
        echo "$name leaves\n";
    } finally {
        yield [4, $slot];
    }

    return $name;
}

function main(): Generator
{
    $slot = new Slot();
    $results = yield [1, 0, [call($slot, 'a', 60), call($slot, 'b', 10), call($slot, 'c', 10)]];
    echo implode(',', $results), "\n";
}

Sharp\Internal\drive(main());
?>
--EXPECT--
a enters
a inner
a leaves
b enters
b inner
b leaves
c enters
c inner
c leaves
a,b,c
