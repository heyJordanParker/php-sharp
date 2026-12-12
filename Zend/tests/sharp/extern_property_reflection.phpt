--TEST--
An extern property is a property of its class that Class<T>.properties() lists with its type, its access and its [Key], whose get and set call Eloquent's __get and __set with its key, as each PHP# read and write of it does, so a member named like the key never takes the write, and plain PHP reaches the parent as before
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

// Prints the Eloquent members each step reached, as `Entry` recorded them.
function trace(ExternProperties\Entry $entry): void
{
    foreach ($entry->taken() as $call) {
        echo $call, "\n";
    }
}

$entry = new ExternProperties\Entry();
trace($entry);
$stored = $entry->store('written');
trace($entry);
var_dump($stored);
$charged = $entry->charge(250);
trace($entry);
var_dump($charged);
$noted = $entry->noted('first');
trace($entry);
var_dump($noted);
$held = $entry->held();
trace($entry);
var_dump($held);
$reflected = \ExternProperties\Reach::call($entry, 'reflected');
trace($entry);
var_dump($reflected);
var_dump($entry->getAttributes());
$entry->note = new DateTimeImmutable('2026-01-01');
trace($entry);
$isset = isset($entry->note);
trace($entry);
$class = get_class($entry->note);
trace($entry);
var_dump($isset, $class);
unset($entry->note);
trace($entry);
$isset = isset($entry->note);
trace($entry);
var_dump($isset, property_exists($entry, 'stored'), property_exists($entry, 'note'));
?>
--EXPECT--
setAttribute a
getAttribute a
string(7) "written"
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
array(4) {
  [0]=>
  int(250)
  [1]=>
  int(252)
  [2]=>
  int(252)
  [3]=>
  int(251)
}
getAttribute note
setAttribute note
getAttribute note
array(2) {
  [0]=>
  string(5) "first"
  [1]=>
  string(5) "first"
}
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute total_cents
setAttribute total_cents
getAttribute note
int(4)
setAttribute a
getAttribute a
getAttribute a
array(16) {
  [0]=>
  array(5) {
    [0]=>
    string(1) "a"
    [1]=>
    string(10) "attributes"
    [2]=>
    string(6) "stored"
    [3]=>
    string(10) "totalCents"
    [4]=>
    string(4) "note"
  }
  [1]=>
  array(3) {
    [0]=>
    string(5) "trace"
    [1]=>
    string(5) "calls"
    [2]=>
    string(10) "attributes"
  }
  [2]=>
  bool(true)
  [3]=>
  bool(true)
  [4]=>
  bool(true)
  [5]=>
  array(1) {
    [0]=>
    string(1) "a"
  }
  [6]=>
  bool(true)
  [7]=>
  bool(true)
  [8]=>
  bool(true)
  [9]=>
  array(1) {
    [0]=>
    string(11) "total_cents"
  }
  [10]=>
  int(0)
  [11]=>
  NULL
  [12]=>
  NULL
  [13]=>
  bool(true)
  [14]=>
  string(17) "set by reflection"
  [15]=>
  string(17) "set by reflection"
}
array(3) {
  ["a"]=>
  string(17) "set by reflection"
  ["total_cents"]=>
  int(258)
  ["note"]=>
  string(5) "first"
}
setAttribute note
offsetExists note
getAttribute note
getAttribute note
bool(true)
string(17) "DateTimeImmutable"
offsetUnset note
offsetExists note
getAttribute note
bool(false)
bool(false)
bool(false)
