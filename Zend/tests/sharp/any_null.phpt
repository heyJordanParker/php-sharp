--TEST--
PHP# Any refuses null from plain PHP, as a parameter, a property, a List element and a Map value, while Any? takes it
--FILE--
<?php

require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

use Strict\NonNull;

$calls = [
    'keep 1' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'keep', 1),
    'keep null' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'keep', null),
    'count [1, "a"]' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'count', [1, 'a']),
    'count [1, null]' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'count', [1, null]),
    'size [a: 1]' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'size', new Sharp\Map(['a', 1])),
    'size [a: null]' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'size', new Sharp\Map(['a', null])),
    'loose null' => fn () => \Strict\Reach::stat(\Strict\NonNull::class, 'loose', null),
    'set 2' => function () { $holder = new NonNull(); \Strict\Reach::write($holder, 'value', 2); return \Strict\Reach::read($holder, 'value'); },
    'set null' => function () { $holder = new NonNull(); \Strict\Reach::write($holder, 'value', null); return \Strict\Reach::read($holder, 'value'); },
];
foreach ($calls as $name => $call) {
    try {
        $result = var_export($call(), true);
    } catch (TypeError $error) {
        $result = $error->getMessage();
    }
    echo $name, ': ', $result, "\n";
}
--EXPECTF--
keep 1: 1
keep null: Strict\NonNull::keep(): Argument #1 ($value) must be of type Any, null given, called in %s on line %d
count [1, "a"]: 2
count [1, null]: Strict\NonNull::count(): Argument #1 ($values) must be of type List<Any>, array given: [1] expected Any, got null, called in %s on line %d
size [a: 1]: 1
size [a: null]: Strict\NonNull::size(): Argument #1 ($values) must be of type Map<string, Any>, Sharp.Map given: ["a"] expected Any, got null, called in %s on line %d
loose null: NULL
set 2: 2
set null: Cannot assign null to property Strict\NonNull::$value of type Any
