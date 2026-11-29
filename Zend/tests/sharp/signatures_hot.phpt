--TEST--
PHP# union, promoted, variadic, spread and named-argument calls run hot, in each mode the suite runs them
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

for ($round = 0; $round < 100; $round++) {
    $values = [$round, 2, 3];
    $made = new Demo\Signatures("none", ...$values);
    $results = [
        Demo\Signatures::sum(1, 2, 3),
        Demo\Signatures::sum(...$values),
        Demo\Signatures::spread(2, 7, 3),
        Demo\Signatures::spread(...$values),
        Demo\Signatures::made(4, 5),
        Demo\Signatures::made(...$values),
        Demo\Signatures::made(),
        $made->label(7),
        $made->label("seven"),
        $made->isSame($made),
        $made->isSame($round + 5),
        $made->doubled($round, 2),
    ];
}

var_dump(...$results);

try {
    Demo\Signatures::sum(1, "two");
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}

try {
    $made->label([]);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}

try {
    $made->isSame("nine");
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
--EXPECTF--
int(6)
int(104)
int(19)
int(203)
int(9)
int(104)
string(4) "none"
int(7)
string(5) "seven"
bool(true)
bool(true)
int(202)
Demo\Signatures::sum(): Argument #2 must be of type int, string given, called in %ssignatures_hot.php on line 26
Demo\Signatures::label(): Argument #1 ($id) must be of type string|int, array given, called in %ssignatures_hot.php on line 32
Demo\Signatures::isSame(): Argument #1 ($other) must be of type Demo\Signatures|int, string given, called in %ssignatures_hot.php on line 38
