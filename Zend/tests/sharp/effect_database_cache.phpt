--TEST--
PHP# Database runs SQL through PDO with parameters and transactions, and Cache keeps Bytes in a SQLite file until they expire
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Time\Duration;

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
var_dump(Sharp\Internal\drive($database->execute('CREATE TABLE orders (id INTEGER PRIMARY KEY, sku TEXT, cents INTEGER)')));
var_dump(Sharp\Internal\drive($database->execute('INSERT INTO orders (sku, cents) VALUES (?, ?), (?, ?)', ['tea', 450, 'cake', 300])));
$rows = Sharp\Internal\drive($database->query('SELECT sku, cents FROM orders ORDER BY id'));
var_dump(count($rows), get_debug_type($rows[0]));
var_dump(Sharp\Internal\drive($database->query('SELECT sku FROM orders WHERE cents > ?', [1000])));
var_dump(get_debug_type(Sharp\Internal\drive($database->queryFirst('SELECT sku FROM orders WHERE cents < ?', [400]))), Sharp\Internal\drive($database->queryFirst('SELECT sku FROM orders WHERE id = 9')));
$ledger = new Demo\Ledger($database);
var_dump(Sharp\Internal\drive($ledger->skus('sku')), Sharp\Internal\drive($ledger->cheapest('cents')));
var_dump(Sharp\Internal\drive($database->scalar('SELECT SUM(cents) FROM orders')), Sharp\Internal\drive($database->scalar('SELECT sku FROM orders WHERE id = 9')));

try {
    Sharp\Internal\drive($database->transaction(function () use ($database): Generator {
        yield from $database->execute('DELETE FROM orders');
        throw new LogicException('stop');
    }));
} catch (LogicException $e) {
}
var_dump(Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM orders')));
var_dump(Sharp\Internal\drive($database->transaction(fn () => $database->execute('DELETE FROM orders WHERE sku = ?', ['cake']))));
var_dump(Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM orders')));

try {
    Sharp\Internal\drive($database->query('SELECT * FROM missing'));
} catch (RuntimeException $e) {
    echo $e::class, "\n";
}

$path = sys_get_temp_dir() . '/sharp-effect-cache-' . getmypid() . '.sqlite';
$cache = new Sharp\Data\SystemCache($path);
var_dump(Sharp\Internal\drive($cache->get('rate')));
Sharp\Internal\drive($cache->set('rate', '1.25'));
var_dump(Sharp\Internal\drive($cache->get('rate')));
Sharp\Internal\drive($cache->set('rate', '1.30', Duration::ofSeconds(60)));
var_dump(Sharp\Internal\drive((new Sharp\Data\SystemCache($path))->get('rate')));
Sharp\Internal\drive($cache->set('stale', 'old', new Duration(-1_000_000_000)));
var_dump(Sharp\Internal\drive($cache->get('stale')));
Sharp\Internal\drive($cache->remove('rate'));
Sharp\Internal\drive($cache->remove('never-set'));
var_dump(Sharp\Internal\drive($cache->get('rate')));
$made = 0;
// The function returns PHP's string, which crosses into Bytes as its bytes, and plain PHP gets the bytes back as it.
$make = function () use (&$made): Generator { $made++; return "made $made"; yield; };
var_dump(Sharp\Internal\drive($cache->getOrCreate('lazy', $make)), Sharp\Internal\drive($cache->getOrCreate('lazy', $make)), $made);
try {
    Sharp\Internal\drive($cache->get(''));
} catch (ValueError $e) {
    echo $e::class, ': ', $e->getMessage(), "\n";
}
unset($cache);
unlink($path);
?>
--EXPECT--
int(0)
int(2)
int(2)
string(5) "array"
array(0) {
}
string(5) "array"
NULL
array(2) {
  [0]=>
  string(3) "tea"
  [1]=>
  string(4) "cake"
}
int(300)
int(750)
NULL
int(2)
int(1)
int(1)
PDOException
NULL
string(4) "1.25"
string(4) "1.30"
NULL
NULL
string(6) "made 1"
string(6) "made 1"
int(1)
ValueError: Cache.get: the key is empty
