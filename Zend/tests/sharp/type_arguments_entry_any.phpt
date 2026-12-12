--TEST--
A written Any? type argument matches only Any? when plain PHP enters a PHP# method
--FILE--
<?php
require __DIR__ . '/type_arguments_entry.inc'; require_once __DIR__ . '/harness/Reach.inc';

use App\Box;
use App\Queue;
use Checks\Pages;

attempt(fn () => \Checks\Reach::stat(\Checks\Pages::class, 'open', new Box()));
attempt(fn () => \Checks\Reach::stat(\Checks\Pages::class, 'open', Queue::box()));
?>
--EXPECTF--
opened
Checks\Pages::open(): Argument #1 ($box) must be of type App.Box<Any?>, App.Box<int> given, called in %s on line %d
