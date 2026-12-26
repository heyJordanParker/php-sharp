--TEST--
A query filter the context declares reads the tenant again on each query, of each context, and stays on the set, an include, a lambda that reads the relation, count, any, fromSql, executeUpdate and executeDelete, until ignoreQueryFilters names it, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$files = [
    'app/Data/OwnData.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.ModelBuilder;

        public class OwnData : ShopData
        {
            public OwnData(Database database, Tenant tenant) : super(database, tenant) {}

            protected override void onModelCreating(ModelBuilder model)
            {
                const own = this.tenant.id;
                model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == own);
            }
        }
        SHARP,
];

$root = container_project('query-filter', $files + shop_files(<<<'SHARP'
    namespace App.Data;

    public class Queries
    {
        public Queries(private ShopData data) {}

        public async List<string> notes() =>
            (await this.data.orders.sortedBy(order => order.id).toList()).map(order => order.note ?? "");

        public async int count() => await this.data.orders.count();

        public async bool anyNoted(string note) => await this.data.orders.filter(order => order.note == note).any();

        public async List<string> linesOfNoted(string note) =>
            (await this.data.lines.filter(line => line.order.note == note).toList()).map(line => line.title ?? "");

        public async List<string> written() =>
            (await this.data.orders
                .fromSql("SELECT * FROM orders WHERE customer_id > ?", [0])
                .sortedByDescending(order => order.id)
                .toList())
                .map(order => order.note ?? "");

        public async List<string> everyTenant() =>
            (await this.data.orders.ignoreQueryFilters([ShopFilter.Tenant]).sortedBy(order => order.id).toList())
                .map(order => order.note ?? "");

        public async int rename(string note) =>
            await this.data.orders.executeUpdate(row => row.set(order => order.note, order => note));

        public async int clear() => await this.data.orders.executeDelete();
    }
    SHARP));

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    shop_tables($database, $driver);
    $tenant = new App\Data\Tenant();
    $data = new App\Data\ShopData($database, $tenant);
    $customer = new App\Data\Customer('Anna', 'anna@x.com');
    $data->customers->add($customer);
    foreach ([[1, 'one'], [2, 'two'], [1, 'three']] as [$owner, $note]) {
        $order = new App\Data\Order($owner, [], new App\Data\OrderDetails(), $note);
        $order->customer = $customer;
        $data->orders->add($order);
        $line = new App\Data\OrderLine(true, "line of $note");
        $line->order = $order;
        $data->lines->add($line);
    }
    BlockOn::run($data->saveChanges());

    $shop = new App\Data\Tenant();
    $queries = new App\Data\Queries(new App\Data\ShopData($database, $shop));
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
        foreach ([App\Data\ShopData::class, App\Data\OwnData::class] as $class) {
            $context = new $class($database, $other);
            $seen = implode(',', BlockOn::run((new App\Data\Queries($context))->notes()));
            $held = WeakReference::create($context);
            unset($context);
            $lines[] = 'another ' . substr(strrchr($class, '\\'), 1) . " of tenant $id: $seen, freed " . var_export($held->get() === null, true);
        }
    }
    $lines[] = 'ignored: ' . implode(',', BlockOn::run($queries->everyTenant()));
    $renamed = BlockOn::run($queries->rename('mine'));
    // A context that already tracks a row keeps the values it read, so a new one reads what the bulk write left.
    $queries = new App\Data\Queries(new App\Data\ShopData($database, $shop));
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
remove_project($root);
?>
--EXPECT--
tenant 1: one,three, count 2, any two false, fromSql three,one, lines of two []
tenant 2: two, count 1, any two true, fromSql two, lines of two [line of two]
another ShopData of tenant 2: two, freed true
another OwnData of tenant 2: two, freed true
another ShopData of tenant 1: one,three, freed true
another OwnData of tenant 1: one,three, freed true
ignored: one,two,three
renamed 1: one,mine,three
deleted 1: one,three
