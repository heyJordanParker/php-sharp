--TEST--
A timeout a call of a fork makes ends that call alone: its sibling runs on, and the timeout gives false and null once the call's cleanup ended
--FILE--
<?php

function slow(): Generator
{
    try {
        yield "sleep\n5000";
    } finally {
        yield "sleep\n10";
        echo "slow cleaned up\n";
    }
}

function limited(): Generator
{
    return yield [2, slow(), 30 * 1_000_000];
}

function quick(): Generator
{
    yield "sleep\n80";
    echo "quick ended\n";

    return 'quick';
}

function main(): Generator
{
    return yield [1, 0, [limited(), quick()]];
}

echo json_encode(Sharp\Internal\drive(main())), "\n";
?>
--EXPECT--
slow cleaned up
quick ended
[[false,null],"quick"]
