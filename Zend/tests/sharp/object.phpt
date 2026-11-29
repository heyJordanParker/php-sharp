--TEST--
PHP# Object holds any object, runs as PHP's object, and is narrowed by is
--FILE--
<?php

require __DIR__ . '/harness/Probe.inc';
require __DIR__ . '/vendor/autoload.php';

use Holders\Ids;
use Holders\Ticket;

$ticket = new Ticket();
$plain = new stdClass();

var_dump(Ids::identity($ticket) === spl_object_id($ticket));
var_dump(Ids::either(null, $plain) === $plain);
var_dump(Ids::either($ticket, $plain) === $ticket);
echo Ids::describe($ticket), "\n";
echo Ids::describe($plain), "\n";

try {
    Ids::identity(5);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}

try {
    Ids::either(null, null);
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
--EXPECTF--
bool(true)
bool(true)
bool(true)
T7
other
Holders\Ids::identity(): Argument #1 ($value) must be of type object, int given, called in %s on line %d
Holders\Ids::either(): Argument #2 ($fallback) must be of type object, null given, called in %s on line %d
