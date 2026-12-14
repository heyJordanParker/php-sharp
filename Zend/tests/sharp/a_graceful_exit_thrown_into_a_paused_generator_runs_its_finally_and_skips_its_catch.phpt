--TEST--
zend_generator_throw_exception throws PHP's graceful exit into a paused generator, whose finally blocks run and whose catch blocks do not
--EXTENSIONS--
zend_test
--FILE--
<?php

function inner() {
    try {
        yield 'request';
        echo "not reached\n";
    } catch (Throwable $e) {
        echo "inner catch\n";
    } finally {
        echo "inner finally\n";
    }
}

function outer() {
    try {
        yield from inner();
    } catch (Throwable $e) {
        echo "outer catch\n";
    } finally {
        echo "outer finally\n";
        yield 'cleanup';
        echo "cleanup finished\n";
    }
}

$generator = outer();
echo $generator->current(), "\n";
zend_test_generator_throw_graceful_exit($generator);
echo $generator->current(), "\n";
$generator->next();
echo "not reached: the exit ends the script once the cleanup is done\n";
?>
--EXPECT--
request
inner finally
outer finally
cleanup
cleanup finished
