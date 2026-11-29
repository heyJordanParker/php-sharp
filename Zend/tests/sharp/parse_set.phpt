--TEST--
A parse that reads a PHP array into a Set returns that Set, each element once in first order, as a List or a Map does: for Set<string> itself and for a struct's Set<string> field, and a Map<int, string> keeps its int keys
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

echo Demo\SetReads::set(['a', 'a', 'b']), "\n";
echo Demo\SetReads::tagged(['tags' => ['x']]), "\n";
echo Demo\SetReads::map(['a' => 1]), "\n";
echo Demo\SetReads::intKeyed([4 => 'a']), "\n";
?>
--EXPECT--
["a","b"]
["x"]
{"a":1}
true {"4":"a"}
