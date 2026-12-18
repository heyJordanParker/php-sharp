--TEST--
PHP# constant values the preload request already read, a lambda and a plain case of an enum whose other cases carry data among them, give the same values in each request, as attribute arguments, parameter defaults, enum case values and pattern values do
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-constant-values-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/harness/Attributes.php';
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/ArgumentException.sharp';
require TESTS . '/vendor/heyjordanparker/php-sharp-composer/library/Sharp/ArgumentOutOfRangeException.sharp';
require TESTS . '/ConstantValues/Plan.sharp';
require TESTS . '/ConstantValues/Tier.sharp';
require TESTS . '/ConstantValues/Rates.sharp';
require TESTS . '/ConstantValues/Billing.sharp';
require TESTS . '/ConstantValues/Code.sharp';
require TESTS . '/ConstantValues/Forms.sharp';
require TESTS . '/constant_values.inc';

constant_values();
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
var_dump(class_exists(ConstantValues\Billing::class, false));
echo constant_values(), "\n";
echo constant_values(), "\n";
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
{"constants":[3,"free","Trial: 14 days",999,true,"free",8,10,3,true,"Sharp\\ArgumentOutOfRangeException: Undefined array key 9","free tier","3 days"],"plain PHP":[["free","pro"],true,true],"data case":[true,true,true,true,3],"enum cases":["long","pro","trial-14","999","free"],"attribute":["Trial: 14 days","free",true,8,"free",999],"defaults":"3 free Trial: 14 days 999 true free 8","patterns":["grace","price","other",true,true,true,true]}
{"constants":[3,"free","Trial: 14 days",999,true,"free",8,10,3,true,"Sharp\\ArgumentOutOfRangeException: Undefined array key 9","free tier","3 days"],"plain PHP":[["free","pro"],true,true],"data case":[true,true,true,true,3],"enum cases":["long","pro","trial-14","999","free"],"attribute":["Trial: 14 days","free",true,8,"free",999],"defaults":"3 free Trial: 14 days 999 true free 8","patterns":["grace","price","other",true,true,true,true]}
