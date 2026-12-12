--TEST--
PHP# lambdas that the preload request already made, one capturing nothing, one a local, one this, one in a static method, one passed to a plain PHP method, one in a field and one in an interface's default body that two classes implement, run again in each request
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-lambdas-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/vendor/autoload.php';
require TESTS . '/harness/Reach.inc';
require TESTS . '/PreloadedLambdas/Labeled.sharp';
require TESTS . '/PreloadedLambdas/Shapes.sharp';
require TESTS . '/PreloadedLambdas/StoredStep.sharp';

function lambda_shapes(): string
{
    $shapes = new PreloadedLambdas\Shapes();
    $stored = new PreloadedLambdas\StoredStep();

    return implode(' ', [
        $shapes->capturesNothing(),
        $shapes->capturesLocal(),
        $shapes->usesThis(),
        PreloadedLambdas\Shapes::inStaticMethod(),
        \PreloadedLambdas\Reach::call($shapes, 'passedToPlainPhp'),
        $stored->run(),
        $shapes->label(),
        $stored->label(),
    ]);
}

lambda_shapes();
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
echo lambda_shapes(), "\n";
echo lambda_shapes(), "\n";
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
8 12 8 8 8 108 label:shapes label:stored
8 12 8 8 8 108 label:shapes label:stored
