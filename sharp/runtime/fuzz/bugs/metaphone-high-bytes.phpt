--TEST--
metaphone() passes over bytes that are no letters
--FILE--
<?php
echo metaphone("\xC5\x89A"), "\n";
?>
--EXPECT--

