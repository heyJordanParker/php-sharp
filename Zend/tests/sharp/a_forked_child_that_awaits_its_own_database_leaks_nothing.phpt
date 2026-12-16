--TEST--
A child that pcntl_fork made of a process whose I/O runtime runs opens its own database connection, awaits a statement on it and exits, and LeakSanitizer finds nothing leaked in any child
--EXTENSIONS--
pdo_sqlite
pcntl
--SKIPIF--
<?php
if (!getenv('SKIP_ASAN')) die('skip only an ASAN build checks forked children for leaks');
?>
--FILE--
<?php
$base = sys_get_temp_dir() . '/sharp-fork-leaks-' . getmypid();
file_put_contents("$base.php", '<?php
require ' . var_export(__DIR__ . '/vendor/autoload.php', true) . ';

$path = ' . var_export("$base.sqlite", true) . ';
$database = new Sharp\Data\SystemSqliteDatabase($path);
Sharp\Internal\drive($database->execute("CREATE TABLE entries (n INTEGER)"));
foreach ([1, 2] as $n) {
    $child = pcntl_fork();
    if ($child === 0) {
        $own = new Sharp\Data\SystemSqliteDatabase($path);
        Sharp\Internal\drive($own->execute("INSERT INTO entries (n) VALUES (?)", [$n]));
        exit(0);
    }
    pcntl_waitpid($child, $status);
}
echo Sharp\Internal\drive($database->scalar("SELECT count(*) FROM entries")), " rows\n";
');

$process = proc_open([PHP_BINARY, "$base.php"], [1 => ['pipe', 'w'], 2 => ['pipe', 'w']], $pipes);
$printed = stream_get_contents($pipes[1]);
$errors = stream_get_contents($pipes[2]);
$status = proc_close($process);
echo 'the parent counts ', $printed;
echo 'exit status ', $status, "\n";
echo substr_count($errors, 'LeakSanitizer: detected memory leaks'), " leak reports\n";
if (str_contains($errors, 'LeakSanitizer: detected memory leaks')) {
    echo $errors;
}
unlink("$base.php");
unlink("$base.sqlite");
?>
--EXPECT--
the parent counts 2 rows
exit status 0
0 leak reports
