--TEST--
A query filter that reads relations, a related column, a Property from a list, a Regex, a JSON column and a field inside it gives the rows the same condition gives in memory, on 200 orders with a null in every nullable column, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/shop_project.inc';

$root = container_project('query-lambdas', shop_files(<<<'SHARP'
    namespace App.Data;

    import Sharp.Data.Database;
    import Sharp.Data.TableQuery;
    import Sharp.Text.Regex;

    public class Queries
    {
        public Queries(private Database database) {}

        private async List<Order> withLines() =>
            await this.database.from<Order>().include(order => order.lines).include(order => order.customer).toList();

        private List<int> ids(List<Order> orders) => orders.map(order => order.id).sortedBy(id => id);

        public async List<List<List<int>>> run(string domain, string gift)
        {
            const orders = this.database.from<Order>();
            const loaded = await this.withLines();
            const some = [1, 2, 3];
            List<List<List<int>>> found = [];
            found.add([
                this.ids(await orders.filter(order => order.lines.any(line => line.paid)).toList()),
                this.ids(loaded.filter(order => order.lines.any(line => line.paid))),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.lines.all(line => line.paid)).toList()),
                this.ids(loaded.filter(order => order.lines.all(line => line.paid))),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.lines.isEmpty()).toList()),
                this.ids(loaded.filter(order => order.lines.isEmpty())),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.customer.email.endsWith(domain)).toList()),
                this.ids(loaded.filter(order => order.customer.email.endsWith(domain))),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.customer.note == null).toList()),
                this.ids(loaded.filter(order => order.customer.note == null)),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.labels.contains(gift)).toList()),
                this.ids(loaded.filter(order => order.labels.contains(gift))),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.details.viewers > 3).toList()),
                this.ids(loaded.filter(order => order.details.viewers > 3)),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.details.channel == null).toList()),
                this.ids(loaded.filter(order => order.details.channel == null)),
            ]);
            found.add([
                this.ids(await orders.filter(order => !(order.details.channel?.isEmpty() ?? false)).toList()),
                this.ids(loaded.filter(order => !(order.details.channel?.isEmpty() ?? false))),
            ]);
            found.add([
                this.ids(await orders.filter(order => order.details.channel?.isNotEmpty() ?? false).toList()),
                this.ids(loaded.filter(order => order.details.channel?.isNotEmpty() ?? false)),
            ]);
            found.add([
                this.ids(await orders.filter(order => !some.contains(order.id)).toList()),
                this.ids(loaded.filter(order => !some.contains(order.id))),
            ]);

            return found;
        }

        public List<T> search<T : Object>(List<T> rows, List<Property> columns, Regex pattern) =>
            rows.filter(row => columns.any(column => pattern.matches(column.get(row) as string ?? "")));

        public TableQuery<T> searched<T : Object>(TableQuery<T> rows, List<Property> columns, Regex pattern, Property sort) =>
            rows
                .filter(row => columns.any(column => pattern.matches(column.get(row) as string ?? "")))
                .sortedBy(row => sort.get(row));

        public async List<List<List<int>>> searches(string written)
        {
            const pattern = Regex.parse(written) is Result.Ok(Regex read)
                ? read
                : throw new ArgumentException(written);
            const note = typeof(Order).property("note") ?? throw new ArgumentException("note");
            const name = typeof(Customer).property("name") ?? throw new ArgumentException("name");
            const email = typeof(Customer).property("email") ?? throw new ArgumentException("email");
            const id = typeof(Customer).property("id") ?? throw new ArgumentException("id");
            const customer = typeof(Order).property("customer") ?? throw new ArgumentException("customer");
            const lines = typeof(Order).property("lines") ?? throw new ArgumentException("lines");
            const title = typeof(OrderLine).property("title") ?? throw new ArgumentException("title");
            const loaded = await this.withLines();
            const customers = await this.database.from<Customer>().sortedBy(row => row.id).toList();
            List<List<List<int>>> found = [];
            found.add([
                (await this.searched(this.database.from<Customer>(), [name, email], pattern, id).toList()).map(row => row.id),
                this.search(customers, [name, email], pattern).map(row => row.id),
            ]);
            found.add([
                this.ids(await this.searched(this.database.from<Order>(), [note], pattern, typeof(Order).property("id") ?? note).toList()),
                this.ids(this.search(loaded, [note], pattern)),
            ]);
            found.add([
                this.ids(await this.database.from<Order>()
                    .filter(row => customer.get(row) is Object related && pattern.matches(name.get(related) as string ?? ""))
                    .toList()),
                this.ids(loaded
                    .filter(row => customer.get(row) is Object related && pattern.matches(name.get(related) as string ?? ""))),
            ]);
            found.add([
                this.ids(await this.database.from<Order>()
                    .filter(row => (lines.get(row) as List<Object>)
                        ?.any(value => pattern.matches(title.get(value) as string ?? "")) ?? false)
                    .toList()),
                this.ids(loaded
                    .filter(row => (lines.get(row) as List<Object>)
                        ?.any(value => pattern.matches(title.get(value) as string ?? "")) ?? false)),
            ]);

            return found;
        }
    }
    SHARP));

use Sharp\Testing\BlockOn;

$reports = [];
foreach (query_connections(new App\Data\ShopModel(new App\Data\Tenant())) as $driver => $connect) {
    $database = $connect();
    shop_tables($database, $driver);
    $rows = new App\Data\Rows($database);
    $customers = [];
    foreach ([['Anna', 'anna@x.com', 'vip'], ['bruno', 'bruno@y.com', null], ['Chiara', 'chiara@x.com', ''], ['Dan', 'dan@z.com', null]] as [$name, $email, $note]) {
        $customers[] = BlockOn::run($rows->customer(new App\Data\Customer($name, $email, $note)));
    }
    $titles = [null, 'Lamp', 'shade', 'Bulb', ''];
    for ($i = 0; $i < 200; $i++) {
        $labels = [[], ['gift'], ['gift', 'rush'], ['rush']][$i % 4];
        $details = new App\Data\OrderDetails($i % 7, [null, 'web', 'shop'][$i % 3]);
        $order = new App\Data\Order(1, $labels, $details, [null, 'Lamp for Anna', 'call first'][$i % 3]);
        $order->customer = $customers[$i % 4];
        $order = BlockOn::run($rows->order($order));
        for ($line = 0; $line < $i % 3; $line++) {
            $row = new App\Data\OrderLine(($i + $line) % 2 === 0, $titles[($i + $line) % 5]);
            $row->order = $order;
            BlockOn::run($rows->line($row));
        }
    }

    $queries = new App\Data\Queries($database);
    $lines = [];
    $names = [
        "a paid line",
        "every line paid",
        "no line",
        "the customer's domain",
        "the customer's null note",
        "a gift label",
        "viewers in JSON",
        "a null channel in JSON",
        "no empty channel in JSON",
        "a filled channel in JSON",
        "a list of ids",
        "own columns",
        "another class",
        "a related row",
        "a listed row",
    ];
    $found = [
        ...BlockOn::run($queries->run('@x.com', 'gift')),
        ...BlockOn::run($queries->searches('/an|lamp/i')),
    ];
    foreach ($found as $position => [$database_ids, $memory_ids]) {
        $lines[] = "{$names[$position]}: " . count($database_ids)
            . ($database_ids === $memory_ids ? '' : ' but memory has ' . count($memory_ids));
    }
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
a paid line: 99
every line paid: 100
no line: 67
the customer's domain: 100
the customer's null note: 100
a gift label: 100
viewers in JSON: 84
a null channel in JSON: 67
no empty channel in JSON: 200
a filled channel in JSON: 133
a list of ids: 197
own columns: 2
another class: 67
a related row: 100
a listed row: 40
