--TEST--
A struct's parse of an object keeps no memory, whether the object was built with new stdClass or cast from an array, so a long-lived worker that parses database rows stays flat
--SKIPIF--
<?php
if (getenv("USE_ZEND_ALLOC") === "0") die("skip Zend MM disabled: tracked allocation never updates memory_get_usage()");
?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use DataInOut\Coupon;

// The bytes each parse keeps from call 100 to call 300, after the first calls warmed every cache.
function kept(callable $row): float
{
    for ($call = 1; $call <= 300; $call++) {
        Coupon::parse($row())->unwrap();
        if ($call === 100) {
            gc_collect_cycles();
            $before = memory_get_usage();
        }
    }
    gc_collect_cycles();

    return (memory_get_usage() - $before) / 200;
}

$built = kept(static function (): stdClass {
    $row = new stdClass();
    $row->code = 'SPRING';

    return $row;
});
$cast = kept(static fn (): object => (object) ['code' => 'SPRING']);

echo 'new stdClass: ', $built < 8 ? 'flat' : "$built bytes a parse", "\n";
echo '(object) [...]: ', $cast < 8 ? 'flat' : "$cast bytes a parse", "\n";
?>
--EXPECT--
new stdClass: flat
(object) [...]: flat
