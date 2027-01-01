--TEST--
mb_substr() counts from the end of a UTF-16BE text
--FILE--
<?php
echo bin2hex(mb_substr("\0a\0b\0c", -1, null, "UTF-16BE")), "\n";
?>
--EXPECT--
0063
