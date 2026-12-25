--TEST--
When a call of a fork throws, the others stop at their wait with their finally blocks run and their catch blocks skipped, and the fork throws the error after the cleanup ended
--FILE--
<?php

// Waits at least once, and until `$GLOBALS[$event]` is set, so no clock orders the calls. The count ends the wait of
// a call whose event never comes.
function until(string $event): Generator
{
    $waits = 0;
    do {
        yield "sleep\n1";
    } while (empty($GLOBALS[$event]) && ++$waits < 5000);
}

function failing(): Generator
{
    yield "sleep\n1";
    $GLOBALS['failed'] = true;
    throw new RuntimeException('orders failed');
}

// A call the failure doesn't stop sees it, and says it finished.
function waiting(string $name, ?string $after = null): Generator
{
    try {
        yield from until('failed');
        echo "$name finished\n";
    } catch (Throwable $caught) {
        echo "$name caught\n";
    } finally {
        if ($after !== null) {
            yield from until($after);
        }
        yield "sleep\n1";
        echo "$name cleaned up\n";
        $GLOBALS[$name] = true;
    }
}

function main(): Generator
{
    try {
        yield [1, 0, [waiting('profile'), failing(), waiting('news', 'profile')]];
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
