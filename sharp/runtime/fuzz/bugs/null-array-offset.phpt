--TEST--
null as a key is deprecated
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
$a = ["" => 1];
echo $a[null], "\n";
?>
--EXPECT--
[Using null as an array offset is deprecated, use an empty string instead]
1
