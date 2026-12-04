--TEST--
PHP# ChildProcess.readOutputLine reads a running program's output line by line: each line arrives while the program runs, null once its output ends, and readOutput gives a program's whole output, however large, with no deadlock
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$process = new Sharp\System\SystemProcess();

$cat = $process->start('cat');
$cat->writeInput("one\n");
var_dump($cat->readOutputLine());
$cat->writeInput("two\n");
var_dump($cat->readOutputLine());
$cat->closeInput();
var_dump($cat->readOutputLine(), $cat->wait());

// 1 MB fills the output pipe many times over, so the program ends only while its output is read.
$large = $process->start('sh', ['-c', 'head -c 1048576 /dev/zero']);
var_dump(strlen($large->readOutput()), $large->wait());
?>
--EXPECT--
string(3) "one"
string(3) "two"
NULL
int(0)
int(1048576)
int(0)
