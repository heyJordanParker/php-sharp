--TEST--
parse and createInstance build a PHP# class whose plain PHP parent's extern line says uses none, and createInstance still refuses one whose parent's line declares an effect
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use App\Probe\PlainParents;

echo PlainParents::createChild(), "\n";
echo PlainParents::parseChild(), "\n";
echo PlainParents::createWithheld(), "\n";
?>
--EXPECT--
x
Ok x
App.Probe.Withheld's constructor has an effect, so createInstance can't build it
