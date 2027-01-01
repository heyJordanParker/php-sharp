--TEST--
serialize() and var_export() write a float as echo does
--FILE--
<?php
echo serialize(188616558658035.125), "\n";
?>
--EXPECT--
d:188616558658035.12;
