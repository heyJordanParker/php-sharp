--TEST--
mb_check_encoding() of nothing is deprecated
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
var_dump(mb_check_encoding());
?>
--EXPECT--
[mb_check_encoding(): Calling mb_check_encoding() without argument is deprecated]
bool(true)
