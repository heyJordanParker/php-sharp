--TEST--
A constant the engine registered at startup reads, lists and stays defined, and define() of its name fails
--FILE--
<?php

var_dump(define('E_ALL', 1));
var_dump(E_ALL === constant('E_ALL'), E_ALL !== 1);
var_dump(defined('PHP_VERSION'), constant('PHP_EOL') === "\n");
var_dump(get_defined_constants()['E_ALL'] === E_ALL);
var_dump(get_defined_constants(true)['Core']['E_ALL'] === E_ALL);

var_dump(define('DEFINED_AFTER_STARTUP', 7), DEFINED_AFTER_STARTUP);
var_dump(get_defined_constants(true)['user']);

?>
--EXPECTF--
Warning: Constant E_ALL already defined, this will be an error in PHP 9 in %s on line %d
bool(false)
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
bool(true)
int(7)
array(1) {
  ["DEFINED_AFTER_STARTUP"]=>
  int(7)
}
