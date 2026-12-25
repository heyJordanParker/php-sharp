--TEST--
A SystemLogger writes one JSON line to standard error for each record at or above its minimum level, with the exception's class, message and trace
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Logging\LogLevel;
use Sharp\Logging\SystemLogger;

$root = container_project('system-logger-lines');
$logger = new SystemLogger(LogLevel::Warning);
$logger->information('left out');
$logger->warning('kept', ['order' => 7]);
$logger->error('failed', [], new RuntimeException('boom'));
remove_project($root);
?>
--EXPECTF--
{"timestamp":"%sZ","level":"Warning","message":"kept","fields":{"order":7},"exception":null}
{"timestamp":"%sZ","level":"Error","message":"failed","fields":%s,"exception":{"class":"RuntimeException","message":"boom","trace":"%s"}}
