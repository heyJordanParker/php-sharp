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

// Holds `$first` through one wait at least, then asks for `$second`. With `$after`, it asks only once the other call
// did, so no clock orders the two. The count ends the wait of a call the other never runs beside.
function hold(object $first, object $second, ?string $after = null): Generator
{
    yield [3, $first];
    try {
        $waits = 0;
        do {
            yield "sleep\n1";
        } while ($after !== null && empty($GLOBALS[$after]) && ++$waits < 5000);
        $GLOBALS['asked'] = true;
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
        yield [1, 0, [hold($left, $right), hold($right, $left, 'asked')]];
    } catch (LogicException $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}

Sharp\Internal\drive(main());
?>
--EXPECT--
LogicException: Deadlock: `Right` waits for `Left`, which is held by a call that waits for `Right`.
