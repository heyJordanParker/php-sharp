--TEST--
ctype_digit() of an int is deprecated
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
var_dump(ctype_digit(5));
?>
--EXPECT--
[ctype_digit(): Argument of type int will be interpreted as string in the future]
bool(false)
