--TEST--
A PHP# class calls Sharp.Encoding.Serialized, which allows no classes by default and gives null for text it cannot read or with data after the value, with no warning, and Sharp.Interop.PhpLiteral, which writes a Map, and each Map it holds, as a PHP array literal
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

use Demo\SerializedCalls;

var_dump(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'encode', ['a' => 1]), \Demo\Reach::stat(\Demo\SerializedCalls::class, 'encode', null));
var_dump(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'decode', 'a:1:{s:1:"a";i:1;}'), \Demo\Reach::stat(\Demo\SerializedCalls::class, 'decode', 'b:0;'));
var_dump(get_class(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'decode', 'O:8:"stdClass":0:{}')));
var_dump(get_class(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'decodeAllowing', 'O:8:"stdClass":0:{}', ['stdClass'])));
var_dump(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'literal', [1, 'a' => true]));
var_dump(SerializedCalls::mapLiteral() === var_export(['tea' => 2, 'rows' => [['id' => 'a']]], true));
var_dump(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'decode', 'nope'));
var_dump(\Demo\Reach::stat(\Demo\SerializedCalls::class, 'decode', 'i:1;junk'));
?>
--EXPECT--
string(18) "a:1:{s:1:"a";i:1;}"
string(2) "N;"
array(1) {
  ["a"]=>
  int(1)
}
bool(false)
string(22) "__PHP_Incomplete_Class"
string(8) "stdClass"
string(34) "array (
  0 => 1,
  'a' => true,
)"
bool(true)
NULL
NULL
