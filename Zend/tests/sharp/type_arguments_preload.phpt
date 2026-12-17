--TEST--
A preloaded generic PHP# class or struct gives its objects their type arguments, runs a static's initial value that runs as code once for each type argument, and new throws an Error when its class name reaches a preloaded class of another arity
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-type-arguments-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

class PlainPair
{
}
class_alias(PlainPair::class, 'App\Pair');
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/InvalidOperationException.sharp';
require TESTS . '/TypeArgumentsAlias/Twin.sharp';
require TESTS . '/TypeArgumentsAlias/Maker.sharp';
class_alias(Aliased\Twin::class, 'App\Node');
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Error.sharp';
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Result.sharp';
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/ParseError.sharp';
require TESTS . '/Demo/Stamp.sharp';
require TESTS . '/harness/Probe.php';
require TESTS . '/harness/Reach.php';
require TESTS . '/Structs/Pair.sharp';
require TESTS . '/Structs/Wrapped.sharp';
require TESTS . '/Structs/Structs.sharp';
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
use Aliased\Maker;
use Aliased\Twin;

echo implode(', ', (new ReflectionObject(Maker::twin()))->getTypeArguments()), "\n";
echo implode(', ', (new ReflectionObject(new Twin()))->getTypeArguments()), "\n";
echo implode(', ', Maker::made()), "\n";
foreach ([Maker::pair(...), Maker::node(...)] as $make) {
    try {
        var_dump($make());
    } catch (Error|LogicException $error) {
        echo $error::class, ': ', $error->getMessage(), "\n";
    }
}
$pair = Demo\Structs::pair(1, 'a');
echo implode(', ', (new ReflectionObject($pair))->getTypeArguments()), "\n";
echo Demo\Structs::made(), "\n";
var_dump(Demo\Structs::samePairs($pair, Demo\Structs::pair(1, 'a')), Demo\Structs::keys($pair, Demo\Structs::pair(1, 'a')));
try {
    \Demo\Reach::stat(\Demo\Structs::class, 'parsed', ['first' => 'x', 'second' => 'c']);
} catch (LogicException $error) {
    echo $error->getMessage(), "\n";
}
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
int, string
Any?, Any?
1, 2, 1
Sharp\InvalidOperationException: Class PlainPair declares no type parameters, so new cannot give it <int, string>
Sharp\InvalidOperationException: Class Aliased\Twin declares 2 type parameters, so new cannot give it <int>
int, string
int string | string int
bool(true)
int(1)
first: expected int, got string 'x'
