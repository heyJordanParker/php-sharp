--TEST--
date_parse_from_format() reads an empty text
--FILE--
<?php
echo date_parse_from_format("Y", "")["error_count"], "\n";
?>
--EXPECT--
1
