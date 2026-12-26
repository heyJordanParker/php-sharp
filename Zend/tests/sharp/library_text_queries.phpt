--TEST--
Text that is not UTF-8 crosses into PHP# with each bad byte sequence as U+FFFD, a symbol
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Demo\TextQueries;

echo json_encode(TextQueries::classes("\xff")), "\n";
echo bin2hex(TextQueries::composed("\xff")), "\n";
?>
--EXPECT--
[false,false,false,false,false,false]
efbfbd
