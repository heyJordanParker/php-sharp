--TEST--
Int.parse reads digits of a radix from 2 to 36 in either case, reads Int.MIN, says why a text writes no int, and throws for a radix outside 2 to 36
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('int-radix');
foreach ([['fF', 16], ['Zz', 36], ['101', 2], [(string) PHP_INT_MIN, 10], ['9223372036854775808', 10], [' 7', 10], ['2', 2]] as [$text, $radix]) {
    $result = Sharp\Int::parse($text, $radix);
    echo $result instanceof Sharp\Result\Ok ? $result->value : $result->error->message, "\n";
}
foreach ([1, 37] as $radix) {
    try {
        Sharp\Int::parse('1', $radix);
    } catch (ValueError $refused) {
        echo $refused->getMessage(), "\n";
    }
}
remove_project($root);
?>
--EXPECT--
255
1295
5
-9223372036854775808
Int.parse: "9223372036854775808" is out of range for an int
Int.parse: " 7" is not an int: remove its spaces with trim() first
Int.parse: "2" is not an int in base 2
Int.parse takes a base from 2 to 36, and 1 is not one.
Int.parse takes a base from 2 to 36, and 37 is not one.
