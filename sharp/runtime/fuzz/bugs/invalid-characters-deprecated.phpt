--TEST--
bindec() of other characters is deprecated, and no warning
--FILE--
<?php
set_error_handler(function ($level, $message) { echo $level === E_DEPRECATED ? "deprecated" : "another level", "\n"; return true; });
echo bindec("12"), "\n";
?>
--EXPECT--
deprecated
1
