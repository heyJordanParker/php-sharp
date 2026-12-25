--TEST--
A fork with a limit runs that many of its calls at once and starts the next as one ends, and its results keep the calls' order
--FILE--
<?php

// Waits at least once, and until the call `$after` names ended, so no clock orders the calls. The count ends the wait
// of a call whose `$after` never runs beside it.
function call(string $name, ?string $after = null): Generator
{
    echo "$name started\n";
    $waits = 0;
    do {
        yield "sleep\n1";
    } while ($after !== null && empty($GLOBALS[$after]) && ++$waits < 5000);
    echo "$name ended\n";
    $GLOBALS[$name] = true;

    return $name;
}

function main(): Generator
{
    return yield [1, 2, [call('a', 'd'), call('b'), call('c'), call('d')]];
}

echo implode(',', Sharp\Internal\drive(main())), "\n";
?>
--EXPECT--
a started
b started
b ended
c started
c ended
d started
d ended
a ended
a,b,c,d
