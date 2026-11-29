--TEST--
parse and createInstance through a class value never run a plain PHP constructor that has an effect, parse builds no plain PHP class, and parse through a Class<Object> returns its Result
--FILE--
<?php
require __DIR__ . '/harness/Connections.inc';
require __DIR__ . '/vendor/autoload.php';

function attempt(string $name, Closure $run): void
{
    try {
        echo $name, ': ', $run(), "\n";
    } catch (Throwable $failure) {
        echo $name, ': ', get_class($failure), ': ', $failure->getMessage(), "\n";
    }
}

attempt('parse Connection', fn () => App\Probe\Constructions::parseConnection());
attempt('createInstance Connection', fn () => App\Probe\Constructions::createConnection());
attempt('parse PureConnection', fn () => App\Probe\Constructions::parsePure());
attempt('createInstance PureConnection', fn () => App\Probe\Constructions::createPure());
attempt('parse Order', fn () => App\Probe\Constructions::parseOrder());
attempt('createInstance Order', fn () => App\Probe\Constructions::createOrder());
?>
--EXPECT--
parse Connection: Err Connection's constructor has an effect, so parse can't build it
createInstance Connection: InvalidArgumentException: Connection's constructor has an effect, so createInstance can't build it
parse PureConnection: Err PureConnection is plain PHP, which declares no fields, so parse can't build it
createInstance PureConnection: PureConnection's constructor ran
built
parse Order: Ok a
createInstance Order: built a
