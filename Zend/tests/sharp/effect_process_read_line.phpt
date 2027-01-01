--TEST--
PHP# ChildProcess.readOutputLine reads a running program's output line by line: each line arrives while the program runs, null once its output ends, and readOutput gives a program's whole output, however large, with no deadlock
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$process = new Sharp\CommandLine\SystemProcess();

$cat = $process->start('cat');
Sharp\Internal\drive($cat->writeInput("one\n"));
var_dump(Sharp\Internal\drive($cat->readOutputLine()));
Sharp\Internal\drive($cat->writeInput("two\n"));
var_dump(Sharp\Internal\drive($cat->readOutputLine()));
Sharp\Internal\drive($cat->closeInput());
var_dump(Sharp\Internal\drive($cat->readOutputLine()), Sharp\Internal\drive($cat->wait()));

// 1 MB fills the output pipe many times over, so the program ends only while its output is read.
$large = $process->start('sh', ['-c', 'head -c 1048576 /dev/zero']);
var_dump(strlen(Sharp\Internal\drive($large->readOutput())), Sharp\Internal\drive($large->wait()));
?>
--EXPECT--
string(3) "one"
string(3) "two"
NULL
int(0)
int(1048576)
int(0)
