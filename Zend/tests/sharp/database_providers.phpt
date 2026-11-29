--TEST--
A PHP# program waits for a PostgreSQL notification through PostgresDatabase, which a test fakes, and SQLite's provider of Database runs queries, changes and a transaction
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$postgres = new Sharp\Testing\FakePostgresDatabase([], [new Sharp\Data\Notification('orders', '42', 7)]);
var_dump((new Demo\OrderWatcher($postgres))->next());
var_dump($postgres->listened);

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
var_dump($database->execute('CREATE TABLE orders (id INTEGER PRIMARY KEY, sku TEXT)'));
var_dump($database->execute('INSERT INTO orders (sku) VALUES (?), (?)', ['tea', 'cake']));
var_dump($database->query('SELECT sku FROM orders ORDER BY id'));
var_dump($database->scalar('SELECT COUNT(*) FROM orders'));
var_dump($database->transaction(fn () => $database->execute('DELETE FROM orders WHERE sku = ?', ['cake'])));
var_dump($database->scalar('SELECT COUNT(*) FROM orders'));
?>
--EXPECT--
string(2) "42"
array(1) {
  [0]=>
  string(6) "orders"
}
int(0)
int(2)
array(2) {
  [0]=>
  array(1) {
    ["sku"]=>
    string(3) "tea"
  }
  [1]=>
  array(1) {
    ["sku"]=>
    string(4) "cake"
  }
}
int(2)
int(1)
int(1)
