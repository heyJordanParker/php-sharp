--TEST--
The driver throws a DeadlockError that names the objects when two calls hold one object each and wait for the other's
--FILE--
<?php

final class Left
{
}

final class Right
{
}

function hold(object $first, object $second): Generator
{
    yield [3, $first];
    try {
        yield "sleep\n30";
        yield [3, $second];
        yield [4, $second];
    } finally {
        yield [4, $first];
    }
}

function main(): Generator
{
    $left = new Left();
    $right = new Right();
    try {
        yield [1, 0, [hold($left, $right), hold($right, $left)]];
    } catch (RuntimeException $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}

Sharp\Internal\drive(main());
?>
--EXPECT--
RuntimeException: Deadlock: `Right` waits for `Left`, which is held by a call that waits for `Right`.
