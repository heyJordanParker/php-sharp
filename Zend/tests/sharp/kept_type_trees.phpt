--TEST--
PHP# `is` tests a closure's function type, a generic object, a class value and an iterable the same on every check of a request
--FILE--
<?php

require __DIR__ . '/vendor/autoload.php';

for ($round = 0; $round < 100; $round++) {
    $results = (new KeptTypeTrees\Tests())->tested();
}

foreach ($results as $index => $result) {
    echo $index, ': ', var_export($result, true), "\n";
}
--EXPECT--
0: true
1: false
2: true
3: false
4: true
5: false
6: true
7: false
8: true
9: false
10: true
11: false
