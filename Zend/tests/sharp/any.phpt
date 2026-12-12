--TEST--
PHP# receives Any? from plain PHP, keeps it and passes it back to plain PHP unchanged
--FILE--
<?php

require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

use Demo\Inbox;

$inbox = new Inbox(['plan' => 'pro', 'seats' => 5, 'tags' => ['a', 'b'], 'trial' => null]);
foreach (['plan', 'seats', 'tags', 'trial', 'missing'] as $key) {
    echo $key, ': ', $inbox->show($key), "\n";
}
var_dump(\Demo\Reach::call($inbox, 'read', 'seats'), \Demo\Reach::call($inbox, 'raw', 'tags'), \Demo\Reach::call($inbox, 'raw', 'trial'));
var_dump(\Demo\Reach::call($inbox, 'keep', new ArrayObject([1])) instanceof ArrayObject, \Demo\Reach::call($inbox, 'keep', 1.5));
var_dump($inbox->isPlan('pro'), $inbox->isPlan('free'));

foreach (['plan', 'tags', 'trial'] as $key) {
    $inbox->save($key);
}
foreach (['plan', 'tags', 'trial', 'missing'] as $key) {
    echo "saved $key: ", $inbox->showSaved($key), "\n";
}
var_dump(\Demo\Reach::call($inbox, 'load', 'tags') === ['a', 'b'], \Demo\Reach::call($inbox, 'load', 'missing'));

$plans = 0;
for ($i = 0; $i < 200; $i++) {
    $plans += $inbox->isPlan($i % 2 ? 'pro' : 'free') ? 1 : 0;
    \Demo\Reach::call($inbox, 'keep', \Demo\Reach::call($inbox, 'read', $i % 3 ? 'seats' : 'plan'));
}
echo "plans $plans, last ", json_encode(\Demo\Reach::call($inbox, 'keep', \Demo\Reach::call($inbox, 'read', 'seats'))), "\n";
?>
--EXPECT--
plan: "pro"
seats: 5
tags: ["a","b"]
trial: null
missing: null
int(5)
array(2) {
  [0]=>
  string(1) "a"
  [1]=>
  string(1) "b"
}
NULL
bool(true)
float(1.5)
bool(true)
bool(false)
saved plan: "pro"
saved tags: ["a","b"]
saved trial: null
saved missing: null
bool(true)
NULL
plans 100, last 5
