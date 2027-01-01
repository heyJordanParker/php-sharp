--TEST--
PHP# Console writes standard output and standard error and reads standard input, and Process runs a program from an argument list and exits with an ExitCode, from 0 to 255, skipping every finally
--STDIN--
first line
second line
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Time\Duration;

$console = new Sharp\CommandLine\SystemConsole();
$console->write('no newline, ');
$console->writeLine('then a newline');
var_dump(
    Sharp\Internal\drive($console->readLine()),
    Sharp\Internal\drive($console->readLine()),
    Sharp\Internal\drive($console->readLine()),
);

$process = new Sharp\CommandLine\SystemProcess();
var_dump($process->id() === getmypid());
$php = getenv('TEST_PHP_EXECUTABLE');
$classes = 'require ' . var_export(__DIR__ . '/vendor/autoload.php', true) . ';';

$result = Sharp\Internal\drive($process->run($php, ['-n', '-r', $classes . ' $c = new Sharp\CommandLine\SystemConsole(); $c->write("out"); $c->writeError("err"); exit(3);']));
var_dump($result->exitCode, $result->output, $result->errorOutput, $result->successful);

// The argument reaches the program as it is written, with no shell to read its quotes and semicolons.
$echoed = Sharp\Internal\drive($process->run($php, ['-n', '-r', 'echo $argv[1];', '--', '"quoted"; $(id)']));
var_dump($echoed->output, $echoed->successful);

$exited = Sharp\Internal\drive($process->run($php, ['-n', '-r', $classes . ' try { (new Sharp\CommandLine\SystemProcess())->exit(new Sharp\CommandLine\ExitCode(4)); } finally { echo "finally ran"; }']));
var_dump($exited->exitCode, $exited->output);

// An ExitCode past 255 is refused, as a negative one is, so the process keeps running.
foreach ([-1, 256] as $code) {
    try {
        $process->exit(new Sharp\CommandLine\ExitCode($code));
    } catch (ValueError $e) {
        echo $e::class, ': ', $e->getMessage(), "\n";
    }
}
$highest = Sharp\Internal\drive($process->run($php, ['-n', '-r', $classes . ' (new Sharp\CommandLine\SystemProcess())->exit(new Sharp\CommandLine\ExitCode(255));']));
var_dump($highest->exitCode);

try {
    Sharp\Internal\drive($process->run($php, ['-n', '-r', 'sleep(5);'], Duration::ofMilliseconds(200)));
} catch (RuntimeException $e) {
    echo $e::class, ': ', str_replace($php, '<php>', $e->getMessage()), "\n";
}
?>
--EXPECT--
no newline, then a newline
string(10) "first line"
string(11) "second line"
NULL
bool(true)
int(3)
string(3) "out"
string(3) "err"
bool(false)
string(15) ""quoted"; $(id)"
bool(true)
int(4)
string(0) ""
Sharp\ArgumentException: ExitCode: the code -1 is not from 0 to 255
Sharp\ArgumentException: ExitCode: the code 256 is not from 0 to 255
int(255)
Sharp\IOException: Process.run: <php> ran past its timeout
