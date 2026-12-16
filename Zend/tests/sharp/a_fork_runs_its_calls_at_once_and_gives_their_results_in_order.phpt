--TEST--
A fork the driver serves starts its calls together, so they end in the order their waits end, and it gives each result at the call's place
--FILE--
<?php

function sleeper(string $name, int $milliseconds): Generator
{
    yield "sleep\n$milliseconds";
    echo "$name ended\n";

    return strtoupper($name);
}

function main(): Generator
{
    $results = yield [1, 0, [sleeper('a', 120), sleeper('b', 20), sleeper('c', 60)]];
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
