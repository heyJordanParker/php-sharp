--TEST--
A fork with a limit runs that many of its calls at once and starts the next as one ends, and its results keep the calls' order
--FILE--
<?php

function sleeper(string $name, int $milliseconds): Generator
{
    echo "$name started\n";
    yield "sleep\n$milliseconds";
    echo "$name ended\n";

    return $name;
}

function main(): Generator
{
    return yield [1, 2, [sleeper('a', 120), sleeper('b', 20), sleeper('c', 20), sleeper('d', 20)]];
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
