--TEST--
parse and createInstance build a PHP# class through one routine, which refuses a class whose plain PHP parent's constructor has an effect before the constructor runs, and builds one whose parent's line says uses none
--FILE--
<?php
require __DIR__ . '/harness/Connections.inc';
require __DIR__ . '/vendor/autoload.php';

use App\Probe\ChildBuilds;

echo 'parse ConnectionChild: ', ChildBuilds::parseConnection(), "\n";
echo 'createInstance ConnectionChild: ', ChildBuilds::createConnection(), "\n";
echo 'parse PureChild: ', ChildBuilds::parsePure(), "\n";
echo 'createInstance PureChild: ', ChildBuilds::createPure(), "\n";
?>
--EXPECT--
parse ConnectionChild: Err App.Probe.ConnectionChild's constructor has an effect, so parse can't build it
createInstance ConnectionChild: InvalidArgumentException: App.Probe.ConnectionChild's constructor has an effect, so createInstance can't build it
parse PureChild: PureConnection's constructor ran
Ok
createInstance PureChild: PureConnection's constructor ran
built
