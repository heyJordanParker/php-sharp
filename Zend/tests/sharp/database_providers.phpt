--TEST--
A PHP# program waits for a PostgreSQL notification through PostgresDatabase, which a test fakes, and whose wait has the effect Database, so a function value of it fits `uses Database` and not `uses none`, and SQLite's provider of Database runs queries, changes and a transaction
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/project.inc';

// A project that holds `OrderWatcher.next` in a function value of the effects `uses`, beside the standard library.
function watching(string $name, string $uses): void
{
    $library = 'vendor/heyjordanparker/php-sharp-composer';
    $files = [
        'composer.json' => '{"type": "library", "require": {"heyjordanparker/php-sharp-composer": "*"}, "autoload": {"classmap": ["./", "vendor/heyjordanparker/php-sharp-composer/library/"]}}',
        "$library/composer.json" => '{"name": "heyjordanparker/php-sharp-composer"}',
        'Demo/OrderWatcher.sharp' => file_get_contents(__DIR__ . '/Demo/OrderWatcher.sharp'),
        'Demo/Watching.sharp' => <<<SHARP
            namespace Demo;

            import Sharp.Data.Database;

            public class Watching
            {
                public Function<Async<string?>() $uses> next(OrderWatcher watcher) => watcher.next;
            }
            SHARP,
    ];
    $files += library_sources($library);
    try {
        remove_project(compile_project($name, $files));
        echo "$uses: compiled\n";
    } catch (RuntimeException $e) {
        remove_project(sys_get_temp_dir() . "/sharp-test-$name-" . getmypid());
        echo "$uses: ", implode("\n", preg_grep('/OrderWatcher/', explode("\n", $e->getMessage()))), "\n";
    }
}
watching('watching-database', 'uses Database');
watching('watching-none', 'uses none');

$postgres = new Sharp\Testing\FakePostgresDatabase([], [new Sharp\Data\Notification('orders', '42', 7)]);
var_dump(Sharp\Internal\drive((new Demo\OrderWatcher($postgres))->next()));
var_dump($postgres->listened);

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
var_dump(Sharp\Internal\drive($database->execute('CREATE TABLE orders (id INTEGER PRIMARY KEY, sku TEXT)')));
var_dump(Sharp\Internal\drive($database->execute('INSERT INTO orders (sku) VALUES (?), (?)', ['tea', 'cake'])));
var_dump(Sharp\Internal\drive($database->query('SELECT sku FROM orders ORDER BY id')));
var_dump(Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM orders')));
var_dump(Sharp\Internal\drive($database->transaction(fn () => $database->execute('DELETE FROM orders WHERE sku = ?', ['cake']))));
var_dump(Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM orders')));
?>
--EXPECTF--
uses Database: compiled
uses none: %s `OrderWatcher.next` calls `PostgresDatabase.listen`, which has the effect `Database`, so a pure `Function<Async<string?>()>` cannot hold it.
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
