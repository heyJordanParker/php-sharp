--TEST--
A message holds the bytes that it names
--FILE--
<?php
try {
    pack("\xFF", 1);
} catch (ValueError $e) {
    echo bin2hex($e->getMessage()), "\n";
}
?>
--EXPECT--
5479706520ff3a20756e6b6e6f776e20666f726d617420636f6465
