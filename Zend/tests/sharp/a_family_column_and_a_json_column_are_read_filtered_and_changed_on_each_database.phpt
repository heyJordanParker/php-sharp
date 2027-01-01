--TEST--
A family's case is stored in the columns of its tag and fields, a change of case nulls the first case's columns, a filter reads a case's field, and an update changes a field inside a JSON column, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$root = container_project('family-json', shop_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Time.Instant;

    public class Queries
    {
        public Queries(private Database database) {}

        public async List<string> pausedUntilBefore(Instant now) =>
            (await this.database.from<Account>()
                .filter(account => account.status is Paused paused && paused.until < now)
                .sortedBy(account => account.id)
                .toList())
                .map(account => account.name);

        public async List<string> statuses() =>
            (await this.database.from<Account>().sortedBy(account => account.id).toList()).map(account => account.status is Active active
                ? `${account.name} active ${active.plan}`
                : `${account.name} paused`);

        public async void pause(string name, Instant until)
        {
            const account = await this.database.from<Account>().filter(row => row.name == name).first();
            account.status = new Paused(until);
            await this.database.updateRow(account).execute();
        }

        public async void view()
        {
            await this.database.update<Order>()
                .set(order => order.details.viewers, order => order.details.viewers + 1)
                .execute();
        }

        public async void relabel(List<string> labels)
        {
            const order = await this.database.from<Order>().sortedBy(row => row.id).first();
            order.labels = labels;
            await this.database.updateRow(order).execute();
        }

        public async List<string> orders() =>
            (await this.database.from<Order>().sortedBy(order => order.id).toList()).map(
                order => `${order.labels.join("+")} ${order.details.viewers} ${order.details.channel ?? "-"}`,
            );
    }
    SHARP));

use Sharp\Testing\BlockOn;
use Sharp\Time\Instant;

$reports = [];
foreach (query_connections() as $driver => $connect) {
    $database = $connect();
    shop_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    $customer = BlockOn::run($rows->customer(new App\Data\Customer('Anna', 'anna@x.com')));
    BlockOn::run($rows->account(new App\Data\Account('first', new App\Data\Active('pro'))));
    BlockOn::run($rows->account(new App\Data\Account('second', new App\Data\Paused(new Instant(1790000000, 0)))));
    foreach ([new App\Data\OrderDetails(2, 'web'), new App\Data\OrderDetails(5)] as $details) {
        $order = new App\Data\Order(1, ['gift'], $details);
        $order->customer = $customer;
        BlockOn::run($rows->order($order));
    }

    $queries = fn () => new App\Data\Queries($database);
    $lines = [];
    $lines[] = implode(', ', BlockOn::run($queries()->statuses()));
    $lines[] = 'paused before: ' . implode(',', BlockOn::run($queries()->pausedUntilBefore(new Instant(1800000000, 0))));
    BlockOn::run($queries()->pause('first', new Instant(1795000000, 0)));
    $row = BlockOn::run($database->query("SELECT status, status_plan FROM accounts WHERE name = 'first'"))[0];
    $lines[] = 'first now: ' . $row['status'] . ', plan ' . var_export($row['status_plan'], true);
    $lines[] = 'paused before: ' . implode(',', BlockOn::run($queries()->pausedUntilBefore(new Instant(1800000000, 0))));
    BlockOn::run($queries()->view());
    BlockOn::run($queries()->relabel(['rush', 'gift']));
    $lines[] = implode(', ', BlockOn::run($queries()->orders()));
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
first active pro, second paused
paused before: second
first now: paused, plan NULL
paused before: first,second
rush+gift 3 web, gift 6 -
