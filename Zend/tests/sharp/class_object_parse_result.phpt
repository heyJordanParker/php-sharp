--TEST--
parse through a Class<Object> gives a Result<Object, ParseError>, so a family's variant that withTag finds parses
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

var_dump(App\Probe\TaggedParse::run());
?>
--EXPECT--
bool(true)
