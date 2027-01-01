--TEST--
escapeshellcmd() keeps what follows a character of several bytes
--FILE--
<?php
echo bin2hex(escapeshellcmd("\u{e9};a")), "\n";
?>
--EXPECT--
c3a927275c3b61
