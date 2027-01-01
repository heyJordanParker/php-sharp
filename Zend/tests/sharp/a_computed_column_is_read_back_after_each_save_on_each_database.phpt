--TEST--
A [ComputedColumnSql] property's column is computed by the database: a save never writes it, and reads it back after an insert and an update. A migration writes the column, and a later one adds another beside it, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('computed-column', [
    'app/Data/Sale.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ComputedColumnSql;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("sales")]
        public class Sale
        {
            public int amount { get; set; } = 0;
            public int fee { get; set; } = 0;

            [ComputedColumnSql("amount - fee")]
            public late int net { get; private set; }

            [Key]
            public late int id { get; private set; }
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

            public DbSet<Sale> sales => this.set<Sale>();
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
                const sale = new Sale();
                sale.amount = 100;
                sale.fee = 3;
                data.sales.add(sale);
                await data.saveChanges();
                this.console.writeLine(`added ${sale.net}`);

                sale.fee = 10;
                await data.saveChanges();
                this.console.writeLine(`changed ${sale.net}, ${await data.saveChanges()} written again`);

                const read = await new Shop(this.database).sales.filter(row => row.net == 90).first();
                this.console.writeLine(`read ${read.net}`);
            }
        }
        SHARP,
    'app/Migrations/M20261227000000_CreateSales.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.TableBuilder;

        public class M20261227000000_CreateSales : Migration
        {
            public override string id => "M20261227000000_CreateSales";

            public override void up(MigrationBuilder schema)
            {
                schema.createTable("sales", (TableBuilder table) => {
                    table.column<int>("amount");
                    table.column<int>("fee");
                    table.column<int>("net", computedSql: "amount - fee");
                    table.column<int>("id", generated: true);
                    table.primaryKey(["id"]);
                });
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropTable("sales");
            }
        }
        SHARP,
    'app/Migrations/M20261227000001_AddGross.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;

        public class M20261227000001_AddGross : Migration
        {
            public override string id => "M20261227000001_AddGross";

            public override void up(MigrationBuilder schema)
            {
                schema.addColumn<int>("sales", "gross", computedSql: "(amount + fee)");
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropColumn("sales", "gross");
            }
        }
        SHARP,
]);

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
    migrations_locked($database, function () use ($database, $driver, &$reports) {
        foreach (['sharp_migrations', 'sales'] as $table) {
            Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
        }
        ob_start();
        $migrate = fn (array $all) => Sharp\Internal\drive(new Sharp\Data\Migrations($database, new Sharp\Testing\FakeConsole(), $all)->migrate(new Sharp\Data\MigrateOptions()));
        $migrate([new App\Migrations\M20261227000000_CreateSales()]);
        Sharp\Internal\drive(new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole())->run());
        $migrate([new App\Migrations\M20261227000000_CreateSales(), new App\Migrations\M20261227000001_AddGross()]);
        Sharp\Internal\drive($database->execute('UPDATE sales SET amount = 200'));
        $row = Sharp\Internal\drive($database->query('SELECT net, gross FROM sales'))[0];
        echo "after the second migration: {$row['net']} {$row['gross']}\n";
        $reports[$driver] = ob_get_clean();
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
added 97
changed 90, 0 written again
read 90
after the second migration: 190 210
