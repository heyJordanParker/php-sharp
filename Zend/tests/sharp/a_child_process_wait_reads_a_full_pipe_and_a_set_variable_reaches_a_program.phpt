--TEST--
ChildProcess.wait ends a program that fills both its pipes before anything reads them, readOutput then gives the lines no readOutputLine gave, and a variable Environment sets reaches a program started after it
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('child-pipes');
$process = new Sharp\System\SystemProcess();

$loud = $process->start('sh', ['-c', 'echo first; head -c 1048576 /dev/zero >&2; head -c 1048576 /dev/zero']);
echo drive($loud->readOutputLine()), "\n";
var_dump(drive($loud->wait()), strlen(drive($loud->readOutput())), strlen(drive($loud->readError())));

(new Sharp\System\SystemEnvironment())->setVariable('SHARP_SET', 'seen');
$result = drive($process->run('sh', ['-c', 'echo "$SHARP_SET"; exit 3']));
var_dump($result->output, $result->successful);
remove_project($root);
?>
--EXPECT--
first
int(0)
int(1048576)
int(1048576)
string(5) "seen
"
bool(false)
