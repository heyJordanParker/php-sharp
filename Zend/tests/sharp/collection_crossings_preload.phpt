--TEST--
Plain PHP preloaded with PHP# classes reads each Map and Set they give as a PHP array, though the optimizer and the JIT know every class and property it reads
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-collection-crossings-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/harness/Probe.inc';
require TESTS . '/harness/Reach.inc';
require TESTS . '/Crossings/Level.sharp';
require TESTS . '/Crossings/Weather.sharp';
require TESTS . '/Crossings/Holdings.sharp';
require TESTS . '/Crossings/Crossings.sharp';

// Plain PHP readers preloaded with the PHP# classes, so the optimizer and the JIT know each class and property they
// read, and must still leave each Map and Set read to the code that gives plain PHP its PHP array.
function preloaded_payload(Demo\Holdings $holdings): mixed
{
    return $holdings->payload;
}

function preloaded_payload_count(Demo\Holdings $holdings): int
{
    return count($holdings->payload);
}

function preloaded_rows(Demo\Holdings $holdings): mixed
{
    return $holdings->rows;
}

function preloaded_counts(): mixed
{
    return Demo\Holdings::$counts;
}

function preloaded_counts_index(): mixed
{
    return Demo\Holdings::$counts['c'];
}

function preloaded_payload_index(Demo\Holdings $holdings): mixed
{
    return $holdings->payload['id'];
}

// A plain PHP subclass whose index read of its parent's property the optimizer and the JIT resolve.
final class PreloadedHoldings extends Demo\Holdings
{
    public function ownPayloadIndex(): mixed
    {
        return $this->payload['id'];
    }
}

function preloaded_sizes(): mixed
{
    return Demo\Crossings::sizes();
}

function preloaded_sizes_merged(): array
{
    return array_merge(Demo\Crossings::sizes(), ['c' => 3]);
}

function preloaded_limits(): mixed
{
    return Demo\Holdings::LIMITS;
}

// What plain PHP gets from `$read`, a read of a Map two of whose keys are one PHP array key: the ValueError it throws.
function preloaded_refused(Closure $read): string
{
    try {
        return get_debug_type($read());
    } catch (ValueError $e) {
        return $e->getMessage();
    }
}

function preloaded_mixed_codes(): mixed
{
    return Demo\Holdings::$mixedCodes;
}
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
var_dump(class_exists(Demo\Holdings::class, false));

function received(mixed $value): string
{
    return get_debug_type($value) . ' ' . json_encode($value);
}

$holdings = new Demo\Holdings();
Demo\Holdings::collideCodes();
// Each round runs every read, so the JIT variants compile them before the last round, whose output is printed.
for ($round = 0; $round < 100; $round++) {
    ob_start();
    echo 'a property: ', received(preloaded_payload($holdings)), "\n";
    echo 'count() of a property: ', preloaded_payload_count($holdings), "\n";
    echo 'a List<Map> property: ', received(preloaded_rows($holdings)), "\n";
    echo 'a static property: ', received(preloaded_counts()), "\n";
    echo 'index reads: ', preloaded_counts_index(), ' ', preloaded_payload_index($holdings), ' ', (new PreloadedHoldings())->ownPayloadIndex(), "\n";
    echo 'a return: ', received(preloaded_sizes()), "\n";
    echo 'array_merge() of a return: ', received(preloaded_sizes_merged()), "\n";
    echo 'a constant: ', received(preloaded_limits()), "\n";
    echo 'PHP# reads its own: ', $holdings->payloadClass(), ' ', $holdings->firstRowClass(), ' ', Demo\Holdings::countsClass(), "\n";
    echo 'a static property holding 5 and "5": ', preloaded_refused(preloaded_mixed_codes(...)), "\n";
    echo 'a return holding 5 and "5": ', preloaded_refused(fn () => \Demo\Reach::stat(\Demo\Holdings::class, 'collidedAny')), "\n";
    echo 'a return holding "low" and its case: ', preloaded_refused($holdings->collided(...)), "\n";
    $output = ob_get_clean();
}
echo $output;
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
a property: array {"id":"p1"}
count() of a property: 1
a List<Map> property: array [{"a":1}]
a static property: array {"c":1}
index reads: 1 p1 p1
a return: array {"b":2,"a":1}
array_merge() of a return: array {"b":2,"a":1,"c":3}
a constant: array {"card":100}
PHP# reads its own: Sharp\Map Sharp\Map Sharp\Map
a static property holding 5 and "5": This `Map` holds both `5` and `"5"`, which plain PHP keeps as one key, so it can't become a plain PHP array
a return holding 5 and "5": This `Map` holds both `5` and `"5"`, which plain PHP keeps as one key, so it can't become a plain PHP array
a return holding "low" and its case: This `Map` holds both `"low"` and `Demo.Level.Low`, which plain PHP keeps as one key, so it can't become a plain PHP array
