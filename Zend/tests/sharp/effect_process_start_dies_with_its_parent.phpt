--TEST--
PHP# Process.start binds a program to the one that started it: SIGKILL of the parent ends each program it started, PHP or not, and one started detached lives on, outside sharp test
--EXTENSIONS--
posix
--FILE--
<?php
$server = stream_socket_server('tcp://127.0.0.1:0');
$address = var_export('tcp://' . stream_socket_get_name($server, false), true);
$autoload = var_export(__DIR__ . '/vendor/autoload.php', true);
$folder = tempnam(sys_get_temp_dir(), 'owner');
unlink($folder);
mkdir($folder);

// Each child connects, says its name, and answers every line until the test hangs up.
file_put_contents("$folder/child.php", <<<PHP
<?php
\$test = stream_socket_client($address);
fwrite(\$test, \$argv[1] . "\\n");
while ((\$line = fgets(\$test)) !== false) {
    fwrite(\$test, \$line);
}
PHP);
// A FIFO reads its end once no program holds it open for writing, so one names a program that is no PHP: a shell opens
// it and becomes `cat`, which reads a FIFO that never ends.
foreach (['started', 'ran', 'held'] as $fifo) {
    posix_mkfifo("$folder/$fifo", 0600);
}
$hold = var_export("$folder/held", true);
file_put_contents("$folder/parent.php", <<<PHP
<?php
require $autoload;
\$process = new Sharp\\System\\SystemProcess();
\$bound = \$process->start(PHP_BINARY, [__DIR__ . '/child.php', 'bound']);
\$detached = \$process->start(PHP_BINARY, [__DIR__ . '/child.php', 'detached'], true);
// As in a test worker of sharp test, whose environment names its tests.
putenv('SHARP_TEST_LIST=tests');
\$tested = \$process->start(PHP_BINARY, [__DIR__ . '/child.php', 'tested'], true);
putenv('SHARP_TEST_LIST');
\$script = 'exec 3> "\$0"; exec cat < "\$1"';
\$other = \$process->start('sh', ['-c', \$script, __DIR__ . '/started', $hold]);
\$process->run('sh', ['-c', \$script, __DIR__ . '/ran', $hold]);
PHP);

$parent = proc_open([PHP_BINARY, "$folder/parent.php"], [0 => ['pipe', 'r']], $pipes);
$children = [];
for ($i = 0; $i < 3; $i++) {
    $child = stream_socket_accept($server, 30);
    stream_set_timeout($child, 30);
    $children[trim(fgets($child))] = $child;
}

$others = [fopen("$folder/started", 'r'), fopen("$folder/ran", 'r')];

proc_terminate($parent, 9);

// The connection of a process that has ended reads its end at once, and one still running reads nothing in time.
var_dump(fgets($children['bound']) === false && feof($children['bound']));
var_dump(fgets($children['tested']) === false && feof($children['tested']));
foreach ($others as $other) {
    $read = [$other];
    $write = $except = null;
    var_dump(stream_select($read, $write, $except, 30) === 1 && fread($other, 1) === '');
}
// Ends a `cat` that outlived the parent.
fclose(fopen("$folder/held", 'r+'));
fwrite($children['detached'], "still here\n");
var_dump(fgets($children['detached']));

fclose($children['detached']);
array_map(unlink(...), ["$folder/started", "$folder/ran", "$folder/held"]);
unlink("$folder/parent.php");
unlink("$folder/child.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
bool(true)
string(11) "still here
"
