--TEST--
A save writes only the columns of the row's own case, so a column of another case keeps its default when the row is added, changed or upserted, and gets it back when the row changes its case, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('case-columns', [
    'app/Data/DeliveryStatus.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Tag;

        [Tag("status")]
        public sealed interface DeliveryStatus {}
        SHARP,
    'app/Data/DeliveryStatusReturned.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Key;

        [Key("returned")]
        public struct DeliveryStatusReturned : DeliveryStatus
        {
            public DeliveryStatusReturned(
                [Column("complaints")]
                public string complaints { get; },
                [Column("address")]
                public string address { get; },
            ) {}
        }
        SHARP,
    'app/Data/DeliveryStatusSent.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Key;

        [Key("sent")]
        public struct DeliveryStatusSent : DeliveryStatus
        {
            public DeliveryStatusSent(
                [Column("address")]
                public string address { get; },
            ) {}
        }
        SHARP,
    'app/Data/Delivery.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.Index;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("deliveries")]
        [Index("name", isUnique: true)]
        public class Delivery
        {
            public string name { get; set; } = "";

            [Column("status")]
            public late DeliveryStatus status { get; set; }

            [Key]
            public late int id { get; private set; }

            public static Delivery of(string name, DeliveryStatus status)
            {
                const delivery = new Delivery();
                delivery.name = name;
                delivery.status = status;

                return delivery;
            }
        }
        SHARP,
    'app/Data/Shop.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        public class Shop : DbContext
        {
            public Shop(Database database) : super(database) {}

            public DbSet<Delivery> deliveries => this.set<Delivery>();
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.CommandLine.Console;

        public class Queries
        {
            public Queries(private Database database, private Console console) {}

            public async void run()
            {
                const data = new Shop(this.database);
                data.deliveries.add(Delivery.of("added", new DeliveryStatusSent("a")));
                data.deliveries.add(Delivery.of("moved", new DeliveryStatusReturned("[\"stale\"]", "m")));
                data.deliveries.add(Delivery.of("flipped", new DeliveryStatusReturned("[\"old\"]", "f")));
                this.console.writeLine(`${await data.saveChanges()} added`);

                const read = new Shop(this.database);
                const added = await Queries.named(read, "added");
                this.console.writeLine(`${await read.saveChanges()} written of an unchanged row`);
                added.status = new DeliveryStatusSent("b");
                this.console.writeLine(`${await read.saveChanges()} written of a changed row`);

                await this.upsert(Delivery.of("added", new DeliveryStatusSent("c")));
                await this.upsert(Delivery.of("upserted", new DeliveryStatusSent("u")));
            }

            public async void change()
            {
                const data = new Shop(this.database);
                const moved = await Queries.named(data, "moved");
                moved.status = new DeliveryStatusSent("m");
                await data.saveChanges();
                await this.upsert(Delivery.of("flipped", new DeliveryStatusSent("f")));
            }

            private static async Delivery named(Shop data, string name) =>
                await data.deliveries.filter(row => row.name == name).first();

            private async void upsert(Delivery delivery)
            {
                await new Shop(this.database).deliveries.executeUpsert(
                    [delivery],
                    key => key.match(old => old.name, given => given.name),
                );
            }
        }
        SHARP,
]);

$types = [
    'sqlite' => ['INTEGER PRIMARY KEY', "TEXT NOT NULL DEFAULT '[]'"],
    'pgsql' => ['SERIAL PRIMARY KEY', "jsonb NOT NULL DEFAULT '[]'"],
    'mysql' => ['INT AUTO_INCREMENT PRIMARY KEY', 'JSON NOT NULL DEFAULT (JSON_ARRAY())'],
];
$connections = ['sqlite' => fn () => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $connections['pgsql'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}
$reports = [];
foreach ($connections as $driver => $connect) {
    $database = $connect();
    migrations_locked($database, function () use ($database, $driver, $types, &$reports) {
        [$id, $complaints] = $types[$driver];
        Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS deliveries'));
        Sharp\Internal\drive($database->execute("CREATE TABLE deliveries (id $id, name VARCHAR(20) NOT NULL UNIQUE, status VARCHAR(20) NOT NULL, complaints $complaints, address VARCHAR(20) NOT NULL)"));
        $queries = new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole());
        $show = function () use ($database): void {
            foreach (Sharp\Internal\drive($database->query('SELECT name, status, complaints, address FROM deliveries ORDER BY name')) as $row) {
                echo implode(' ', $row), "\n";
            }
        };
        ob_start();
        Sharp\Internal\drive($queries->run());
        $show();
        $reports[$driver] = ob_get_clean();
        // SQLite can't set a default in an update, so a row that changes its case is checked on the others.
        if ($driver !== 'sqlite') {
            ob_start();
            Sharp\Internal\drive($queries->change());
            $show();
            $changed = ob_get_clean();
            if ($changed !== "added sent [] c\nflipped sent [] f\nmoved sent [] m\nupserted sent [] u\n") {
                echo "$driver after the change of case:\n$changed";
            }
        }
    });
}
echo reset($reports);
foreach ($reports as $driver => $report) {
    if ($report !== reset($reports)) {
        echo "$driver differs:\n$report";
    }
}
remove_project($root);
?>
--EXPECT--
3 added
0 written of an unchanged row
1 written of a changed row
added sent [] c
flipped returned ["old"] f
moved returned ["stale"] m
upserted sent [] u
