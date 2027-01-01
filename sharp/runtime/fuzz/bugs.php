<?php

declare(strict_types=1);

/*
 * Runs each program of bugs/ on the native runtime, and says which still answers other than PHP does.
 * `php bugs.php [<names regex>]`, after `build.sh`. Each is a test that `sharp/bin/phpt` runs too.
 */

$program = dirname(__DIR__, 2) . '/build/fuzz/bin/php';
is_file($program) || exit("bugs.php: build.sh writes $program, which is not there\n");
$folder = sys_get_temp_dir() . '/sharp-fuzz-' . getmypid();
mkdir($folder);
$left = 0;
$tests = preg_grep('/' . ($argv[1] ?? '') . '/', glob(__DIR__ . '/bugs/*.phpt'));
foreach ($tests as $test) {
    preg_match('/^--TEST--\n(.*?)\n--FILE--\n(.*?)\n--EXPECT--\n(.*)$/s', file_get_contents($test), $parts);
    file_put_contents("$folder/test.php", $parts[2]);
    // A test that never ends is killed.
    $command = ['timeout', '-s', 'KILL', '5', $program, "$folder/test.php"];
    $process = proc_open($command, [1 => ['pipe', 'w'], 2 => ['file', '/dev/null', 'w']], $pipes, $folder, ['PATH' => getenv('PATH'), 'TZ' => 'UTC', 'LC_ALL' => 'C']);
    $given = stream_get_contents($pipes[1]);
    $status = proc_close($process);
    $fixed = rtrim($given) === rtrim($parts[3]) && $status === 0;
    $left += $fixed ? 0 : 1;
    $how = match (true) {
        $fixed => 'fixed',
        $status === 9 => 'never ends',
        $status === 11 => 'crashes',
        $status === 6 => 'aborts',
        default => 'differs',
    };
    printf("%-10s  %-32s  %s\n", $how, basename($test, '.phpt'), $parts[1]);
}
unlink("$folder/test.php");
rmdir($folder);
printf("%d of %d bugs are left\n", $left, count($tests));
