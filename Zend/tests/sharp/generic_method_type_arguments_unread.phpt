--TEST--
A generic method called from plain PHP gives the same result whether its body reads its type arguments or not: one that returns its argument, one that returns its type argument's name, one that parses JSON as a list of its type argument, and one that yields values of its type argument from a generator
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use TypeTests\Unread;

echo Unread::unread('kept'), "\n";
echo Unread::named(), "\n";
echo json_encode(Unread::parsed('[1,"a",null]')), "\n";
echo implode(',', iterator_to_array(Unread::repeated('v'), false)), "\n";
?>
--EXPECT--
kept
Any?
[1,"a",null]
v,v
