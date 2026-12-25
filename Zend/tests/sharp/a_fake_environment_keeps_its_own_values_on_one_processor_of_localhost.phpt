--TEST--
A FakeEnvironment keeps its own variables and folder, leaving the process's as they are, on one processor of localhost
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('fake-environment');
$environment = new Sharp\Testing\FakeEnvironment(['run'], ['A' => '1']);
$before = getcwd();
$environment->setVariable('SHARP_FAKE', 'set');
$environment->changeDirectory('/elsewhere');
var_dump(getenv('SHARP_FAKE'), getcwd() === $before);
echo json_encode([$environment->arguments(), $environment->require('SHARP_FAKE'), $environment->variable('HOME'), $environment->currentDirectory(), $environment->processorCount(), $environment->machineName()], JSON_UNESCAPED_SLASHES), "\n";
remove_project($root);
?>
--EXPECT--
bool(false)
bool(true)
[["run"],"set",null,"/elsewhere",1,"localhost"]
