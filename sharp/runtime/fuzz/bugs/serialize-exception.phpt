--TEST--
An exception is serialized and read back
--FILE--
<?php
echo unserialize(serialize(new Exception("why", 3)))->getMessage(), "\n";
?>
--EXPECT--
why
