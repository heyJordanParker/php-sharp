--TEST--
A query filter a model declares reads the tenant again on each query, of each database, and stays on the table, an include, a lambda that reads the relation, count, any, fromSql, an update and a delete, until ignoreQueryFilters names it, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$files = [
    'app/Data/OwnModel.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ModelBuilder;

        public class OwnModel : ShopModel
        {
            public OwnModel(Tenant tenant) : super(tenant) {}

            public override void onModelCreating(ModelBuilder model)
            {
                const own = this.tenant.id;
                model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == own);
            }
        }
        SHARP,
];

$root = container_project('query-filter', $files + shop_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;

    public class Queries
    {
        public Queries(private Database database) {}

        public async List<string> notes() =>
            (await this.database.from<Order>().sortedBy(order => order.id).toList()).map(order => order.note ?? "");

        public async int count() => await this.database.from<Order>().count();

        public async bool anyNoted(string note) => await this.database.from<Order>().filter(order => order.note == note).any();

        public async List<string> linesOfNoted(string note) =>
            (await this.database.from<OrderLine>().filter(line => line.order.note == note).toList()).map(line => line.title ?? "");

        public async List<string> written() =>
            (await this.database.from<Order>()
                .fromSql("SELECT * FROM orders WHERE customer_id > ?", [0])
                .sortedByDescending(order => order.id)
                .toList())
                .map(order => order.note ?? "");

        public async List<string> everyTenant() =>
            (await this.database.from<Order>().ignoreQueryFilters([ShopFilter.Tenant]).sortedBy(order => order.id).toList())
                .map(order => order.note ?? "");

        public async int rename(string note) =>
            await this.database.update<Order>().set(order => order.note, order => note).execute();

        public async int clear() => await this.database.delete<Order>().execute();
    }
    SHARP));

use Sharp\Testing\BlockOn;

$path = sys_get_temp_dir() . '/sharp-query-filter-' . getmypid() . '.sqlite';
$reports = [];
$shop = new App\Data\Tenant();
$connections = query_connections(new App\Data\ShopModel($shop));
$connections['sqlite'] = fn () => new Sharp\Data\SystemSqliteDatabase($path, model: new App\Data\ShopModel($shop));
foreach ($connections as $driver => $connect) {
    $database = $connect();
    shop_tables($database, $driver);
    $shop->id = 1;
    $rows = new App\Data\Rows($database);
    $customer = BlockOn::run($rows->customer(new App\Data\Customer('Anna', 'anna@x.com')));
    foreach ([[1, 'one'], [2, 'two'], [1, 'three']] as [$owner, $note]) {
        $order = new App\Data\Order($owner, [], new App\Data\OrderDetails(), $note);
        $order->customer = $customer;
        $order = BlockOn::run($rows->order($order));
        $line = new App\Data\OrderLine(true, "line of $note");
        $line->order = $order;
        BlockOn::run($rows->line($line));
    }

    $queries = new App\Data\Queries($database);
    $lines = [];
    foreach ([1, 2] as $id) {
        $shop->id = $id;
        $lines[] = "tenant $id: " . implode(',', BlockOn::run($queries->notes())) . ', count ' . BlockOn::run($queries->count())
            . ', any two ' . var_export(BlockOn::run($queries->anyNoted('two')), true)
            . ', fromSql ' . implode(',', BlockOn::run($queries->written()))
            . ', lines of two [' . implode(',', BlockOn::run($queries->linesOfNoted('two'))) . ']';
    }
    foreach ([2, 1] as $id) {
        $other = new App\Data\Tenant();
        $other->id = $id;
        foreach ([App\Data\ShopModel::class, App\Data\OwnModel::class] as $class) {
            $model = new $class($other);
            $reading = query_connections($model);
            $reading['sqlite'] = fn () => new Sharp\Data\SystemSqliteDatabase($path, model: $model);
            $read = $reading[$driver]();
            $seen = implode(',', BlockOn::run((new App\Data\Queries($read))->notes()));
            $held = WeakReference::create($read);
            unset($read, $reading);
            $lines[] = 'another ' . substr(strrchr($class, '\\'), 1) . " of tenant $id: $seen, freed " . var_export($held->get() === null, true);
        }
    }
    $lines[] = 'ignored: ' . implode(',', BlockOn::run($queries->everyTenant()));
    $renamed = BlockOn::run($queries->rename('mine'));
    $lines[] = "renamed $renamed: " . implode(',', BlockOn::run($queries->everyTenant()));
    $lines[] = 'deleted ' . BlockOn::run($queries->clear()) . ': ' . implode(',', BlockOn::run($queries->everyTenant()));
    $reports[$driver] = $lines;
}
foreach (reset($reports) as $line) {
    echo $line, "\n";
}
foreach ($reports as $driver => $lines) {
    if ($lines !== reset($reports)) {
        echo "$driver differs:\n", implode("\n", $lines), "\n";
    }
}
@unlink($path);
remove_project($root);
?>
--EXPECT--
tenant 1: one,three, count 2, any two false, fromSql three,one, lines of two []
tenant 2: two, count 1, any two true, fromSql two, lines of two [line of two]
another ShopModel of tenant 2: two, freed true
another OwnModel of tenant 2: two, freed true
another ShopModel of tenant 1: one,three, freed true
another OwnModel of tenant 1: one,three, freed true
ignored: one,two,three
renamed 1: one,mine,three
deleted 1: one,three
