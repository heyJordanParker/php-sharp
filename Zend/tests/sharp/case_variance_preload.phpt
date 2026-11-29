--TEST--
Plain PHP names a class in any case, so opcache preloads a child whose `baz` in a signature is its parent's `Baz`
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-case-variance-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

class Baz
{
}

class ParentWithBaz
{
    public function take(Baz $value): Baz
    {
        return $value;
    }
}

final class ChildWithBaz extends ParentWithBaz
{
    public function take(baz $value): BAZ
    {
        return $value;
    }
}
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
var_dump(class_exists(ChildWithBaz::class, false));
var_dump(get_class((new ChildWithBaz())->take(new Baz())));
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
string(3) "Baz"
