--TEST--
A query filter or sortedBy that reads a Decimal column throws on SQLite, which stores it as text, and runs on PostgreSQL and MySQL
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('query-lambda-decimal', query_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Decimal;

    public class Queries
    {
        public Queries(private Database database) {}

        public async int above(Decimal limit) => await this.database.from<Order>().filter(order => order.total > limit).count();

        public async List<Order> cheapestFirst() => await this.database.from<Order>().sortedBy(order => order.total).toList();
    }
    SHARP));

use Sharp\Testing\BlockOn;
use Sharp\Decimal;

foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    query_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    foreach ([9, 10, 100] as $total) {
        BlockOn::run($rows->order(new App\Data\Order(Decimal::of($total))));
    }
    $queries = new App\Data\Queries($database);
    foreach (['above' => fn () => BlockOn::run($queries->above(Decimal::of(10))), 'order' => fn () => count(BlockOn::run($queries->cheapestFirst()))] as $name => $run) {
        try {
            $result = $run();
            echo $driver === 'sqlite' ? "sqlite $name: $result\n" : ($result === ($name === 'above' ? 1 : 3) ? '' : "$driver $name: $result\n");
        } catch (Throwable $e) {
            echo "$driver $name: ", get_class($e), ': ', $e->getMessage(), "\n";
        }
    }
}
remove_project($root);
?>
--EXPECT--
sqlite above: Sharp\IOException: `Order.total` is a `Decimal`, which SQLite stores as text, so it can't be compared or ordered there. Compare it in memory after the query.
sqlite order: Sharp\IOException: `Order.total` is a `Decimal`, which SQLite stores as text, so it can't be compared or ordered there. Compare it in memory after the query.
