--TEST--
20 processes that each run executeUpdate on a stock of 10, filtered to a stock above 0, sell it: 10 get 1, 10 get 0 and the stock ends at 0, and executeDelete gives how many rows it deleted, on each database
--EXTENSIONS--
pdo_sqlite
pcntl
--CONFLICTS--
database
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$root = container_project('execute-update', shop_files(<<<'SHARP'
    namespace App.Data;

    public class Queries
    {
        public Queries(private ShopData data) {}

        public async int sell(int id) =>
            await this.data.products
                .filter(product => product.id == id && product.stock > 0)
                .executeUpdate(row => row.set(product => product.stock, product => product.stock - 1));

        public async int stock(int id) => (await this.data.products.filter(product => product.id == id).first()).stock;

        public async int removeEmpty() => await this.data.products.filter(product => product.stock == 0).executeDelete();

        public async bool any(int id) => await this.data.products.filter(product => product.id == id).any();
    }
    SHARP));

use Sharp\Testing\BlockOn;

$path = sys_get_temp_dir() . '/sharp-execute-update-' . getmypid() . '.sqlite';
$connections = query_connections();
$connections['sqlite'] = fn () => new Sharp\Data\SystemSqliteDatabase($path);
foreach ($connections as $driver => $connect) {
    $database = $connect();
    shop_tables($database, $driver);
    $data = new App\Data\ShopData($database, new App\Data\Tenant());
    $lamp = new App\Data\Product('lamp', 10);
    $data->products->add($lamp);
    BlockOn::run($data->saveChanges());
    $id = $lamp->id;
    unset($data, $database);

    $children = [];
    foreach (range(1, 20) as $child) {
        $pid = pcntl_fork();
        if ($pid === 0) {
            $queries = new App\Data\Queries(new App\Data\ShopData($connect(), new App\Data\Tenant()));
            file_put_contents("$path.$child", (string) BlockOn::run($queries->sell($id)));
            exit(0);
        }
        $children[$child] = $pid;
    }
    $sold = [];
    foreach ($children as $child => $pid) {
        pcntl_waitpid($pid, $status);
        $sold[] = file_get_contents("$path.$child");
        unlink("$path.$child");
    }
    $counts = array_count_values($sold);
    ksort($counts);
    $queries = new App\Data\Queries(new App\Data\ShopData($connect(), new App\Data\Tenant()));
    echo "$driver: ", json_encode($counts), ', stock ', BlockOn::run($queries->stock($id));
    echo ', deleted ', BlockOn::run($queries->removeEmpty()), ', left ', var_export(BlockOn::run($queries->any($id)), true), "\n";
    unset($queries);
}
@unlink($path);
remove_project($root);
?>
--EXPECTREGEX--
sqlite: \[10,10\], stock 0, deleted 1, left false(
(pgsql|mysql): \[10,10\], stock 0, deleted 1, left false)*
