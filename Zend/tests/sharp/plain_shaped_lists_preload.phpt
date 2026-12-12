--TEST--
Plain PHP's arrays keyed by int alone arrive as a preloaded PHP# reader's Lists as in a request with no preloading, a constant one the optimizer folds into the reader included
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-plain-shaped-lists-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/harness/Pivot.inc';
require TESTS . '/ShapedLists/ShapedLists.sharp';
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
var_dump(class_exists(Demo\Pivot::class, false), class_exists(Demo\ShapedLists::class, false));
echo implode("\n", Demo\ShapedLists::read('b', 'a', 'kept', 'attached')), "\n";
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
bool(true)
an int-keyed shape is List<int>: true
an int-keyed shape matches [int a, int b]: 11
a list shape matches [int a, int b]: 15
an int-keyed shape matches [int a, ...List<int> rest]: 6
a tuple matches [int a, ...List<int> rest]: 6
an arm after one every tuple matches never runs: 5
a shape's array<int, int> field is List<int>: true
a field array_filter left gaps in is List<int>: true, first 7
a constant array<int, int> with gaps arrives renumbered: 5
a constant shape keyed from 1 arrives renumbered: 7
a list or a map keeps its keys: {"x":1,"y":2}
a map of lists or maps keeps each one's keys: [1,2] {"x":1,"y":2}
