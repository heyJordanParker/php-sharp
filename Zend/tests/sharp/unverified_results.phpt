--TEST--
A result PHP# did not check, from a function value, a PHP# interface a plain PHP class implements, or a collection method that stores a function value's result, is checked where it enters: an int becomes a float, and null or a non-object is refused
--FILE--
<?php

namespace Plain;

require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

use Crossed\Unverified;

final class NullSource implements \Crossed\Source
{
    public function read(): mixed
    {
        return null;
    }
}

$calls = [
    'Function<Any()> giving null' => fn () => \Crossed\Reach::stat(\Crossed\Unverified::class, 'anything', fn () => null),
    'Function<Any()> giving 1' => fn () => \Crossed\Reach::stat(\Crossed\Unverified::class, 'anything', fn () => 1),
    'Function<Object()> giving 5' => fn () => \Crossed\Reach::stat(\Crossed\Unverified::class, 'object', fn () => 5),
    'Source.read() giving null' => fn () => \Crossed\Reach::stat(\Crossed\Unverified::class, 'read', new NullSource()),
    'map' => fn () => Unverified::mapped(fn (int $n) => $n * 2),
    'sumOf' => fn () => Unverified::summed(fn (int $n) => $n * 2),
    'groupBy giving text' => fn () => Unverified::grouped(fn (int $n) => 'key'),
    'associateBy giving text' => fn () => Unverified::associated(fn (int $n) => 'key'),
    'lazy map' => fn () => Unverified::lazy(fn (int $n) => $n * 2),
    'null-safe map' => fn () => Unverified::maybeMapped([1, 2], fn (int $n) => $n * 2),
    'map to Any giving null' => fn () => \Crossed\Reach::stat(\Crossed\Unverified::class, 'anyMapped', fn (int $n) => null),
];
foreach ($calls as $name => $call) {
    try {
        $result = var_export($call(), true);
    } catch (\TypeError $error) {
        $result = $error->getMessage();
    }
    echo $name, ': ', str_replace("\n", ' ', $result), "\n";
}
--EXPECT--
Function<Any()> giving null: Function<Any()>: Return value must be of type Any, null returned
Function<Any()> giving 1: 1
Function<Object()> giving 5: Function<Object()>: Return value must be of type Object, int returned
Source.read() giving null: Crossed.Source.read(): Return value must be of type Any, null returned
map: array (   0 => 2.0,   1 => 4.0, )
sumOf: 6.0
groupBy giving text: Function<float(int)>: Return value must be of type float, string returned
associateBy giving text: Function<float(int)>: Return value must be of type float, string returned
lazy map: array (   0 => 2.0,   1 => 4.0, )
null-safe map: array (   0 => 2.0,   1 => 4.0, )
map to Any giving null: Function<Any(int)>: Return value must be of type Any, null returned
