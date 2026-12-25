--TEST--
A fork the driver serves starts its calls together, so they end in the order their waits end, and it gives each result at the call's place
--FILE--
<?php

// Waits at least once, and until the call `$after` names ended, so no clock orders the calls. The count ends the wait
// of a call whose `$after` never runs beside it.
function call(string $name, ?string $after = null): Generator
{
    $waits = 0;
    do {
        yield "sleep\n1";
    } while ($after !== null && empty($GLOBALS[$after]) && ++$waits < 5000);
    echo "$name ended\n";
    $GLOBALS[$name] = true;

    return strtoupper($name);
}

function main(): Generator
{
    $results = yield [1, 0, [call('a', 'c'), call('b'), call('c', 'b')]];
    echo implode(',', $results), "\n";

    return count($results);
}

var_dump(Sharp\Internal\drive(main()));
?>
--EXPECT--
b ended
c ended
a ended
A,B,C
int(3)
