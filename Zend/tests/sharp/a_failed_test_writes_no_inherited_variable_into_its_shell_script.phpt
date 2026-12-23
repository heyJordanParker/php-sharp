--TEST--
The shell script run-tests.php writes for a failed test holds no variable of the caller's shell, and still runs the test with the variables the test and the runner set
--SKIPIF--
<?php
if (PHP_OS_FAMILY === 'Windows') die('skip the script is a sh script');
?>
--FILE--
<?php
$folder = sys_get_temp_dir() . '/run-tests-script-' . getmypid();
mkdir($folder);
file_put_contents("$folder/failing.phpt", <<<'PHPT'
    --TEST--
    A test that fails
    --ENV--
    GREETING=hello
    --FILE--
    <?php echo getenv('GREETING'), ' ', getenv('TEST_SHARP_EXECUTABLE'), ' ', getenv('OP_SERVICE_ACCOUNT_TOKEN') === false ? 'no token' : 'a token', "\n"; ?>
    --EXPECT--
    something else
    PHPT);

function run(array $command, array $environment): string
{
    $process = proc_open($command, [1 => ['pipe', 'w'], 2 => ['redirect', 1]], $pipes, null, $environment);
    $output = stream_get_contents($pipes[1]);
    proc_close($process);

    return $output;
}

$shell = ['PATH' => getenv('PATH'), 'TMPDIR' => sys_get_temp_dir()];
run([PHP_BINARY, dirname(__DIR__, 3) . '/run-tests.php', '-q', '-p', PHP_BINARY, "$folder/failing.phpt"], $shell + [
    'OP_SERVICE_ACCOUNT_TOKEN' => 'probe',
    'TEST_SHARP_EXECUTABLE' => '/the/sharp',
    'NO_INTERACTION' => '1',
]);

$holding = array_filter(glob("$folder/*"), fn (string $file): bool => $file !== "$folder/failing.phpt" && str_contains(file_get_contents($file), 'probe'));
echo 'files that hold the token: ', count($holding), "\n";
echo run(['/bin/sh', "$folder/failing.sh"], $shell);

array_map(unlink(...), glob("$folder/*"));
rmdir($folder);
?>
--EXPECT--
files that hold the token: 0
hello /the/sharp no token
