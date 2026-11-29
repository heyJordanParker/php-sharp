--TEST--
PHP# + joins two strings, a string and a class name included, and still adds two numbers
--FILE--
<?php

require __DIR__ . '/harness/Probe.inc';
require __DIR__ . '/vendor/autoload.php';

for ($round = 0; $round < 100; $round++) {
    $plus = new Demo\Plus();
    $plus->record('a');
    $results = [
        Demo\Plus::join('Ada', 'Lovelace'),
        Demo\Plus::digits('1', '2'),
        Demo\Plus::folded(),
        Demo\Plus::append('done'),
        $plus->record('b'),
        Demo\Plus::length('ab', 'cde'),
        Demo\Plus::repeat('ab', 3),
        Demo\Plus::list('a', 'b', 'c'),
        Demo\Plus::add(1, 2),
        Demo\Plus::named(),
        Demo\Plus::appendName('Class: '),
    ];
}

var_dump(...$results);
--EXPECT--
string(12) "Ada Lovelace"
string(2) "12"
string(10) "12constant"
string(5) "done!"
string(8) "log: a b"
int(5)
string(6) "ababab"
string(7) "a, b, c"
int(3)
string(16) "Class: Demo\Plus"
string(16) "Class: Demo\Plus"
