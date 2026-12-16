--TEST--
When a call of a fork throws, the others stop at their wait with their finally blocks run and their catch blocks skipped, and the fork throws the error after the cleanup ended
--FILE--
<?php

function failing(): Generator
{
    yield "sleep\n20";
    throw new RuntimeException('orders failed');
}

function waiting(string $name): Generator
{
    try {
        yield "sleep\n5000";
        echo "$name finished\n";
    } catch (Throwable $caught) {
        echo "$name caught\n";
    } finally {
        yield "sleep\n20";
        echo "$name cleaned up\n";
    }
}

function main(): Generator
{
    try {
        yield [1, 0, [waiting('profile'), failing(), waiting('news')]];
    } catch (RuntimeException $failure) {
        echo "thrown: {$failure->getMessage()}\n";
    }
}

Sharp\Internal\drive(main());
?>
--EXPECT--
profile cleaned up
news cleaned up
thrown: orders failed
