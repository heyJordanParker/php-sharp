--TEST--
A row with no column to set, since the database fills each, is added and its key read back, alone and with others in one save, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('default-values', [
    'app/Data/Stamp.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("stamps")]
        public class Stamp
        {
            [Key]
            public late int id { get; private set; }
        }
        SHARP,
    'app/Data/Mark.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.ComputedColumnSql;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("marks")]
        public class Mark
        {
            [ComputedColumnSql("7")]
            public late int seven { get; private set; }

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

            public DbSet<Stamp> stamps => this.set<Stamp>();

            public DbSet<Mark> marks => this.set<Mark>();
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
                const alone = new Stamp();
                data.stamps.add(alone);
                await data.saveChanges();
                this.console.writeLine(`alone ${alone.id}`);

                const first = new Stamp();
                const second = new Stamp();
                const marked = new Mark();
                data.stamps.add(first);
                data.stamps.add(second);
                data.marks.add(marked);
                this.console.writeLine(`${await data.saveChanges()} saved`);
                this.console.writeLine(`several ${first.id} ${second.id}`);
                this.console.writeLine(`marked ${marked.id} ${marked.seven}`);
            }
        }
        SHARP,
    'app/Migrations/M20261227000000_Create.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.TableBuilder;

        public class M20261227000000_Create : Migration
        {
            public override string id => "M20261227000000_Create";

            public override void up(MigrationBuilder schema)
            {
                schema.createTable("stamps", (TableBuilder table) => {
                    table.column<int>("id", generated: true);
                    table.primaryKey(["id"]);
                });
                schema.createTable("marks", (TableBuilder table) => {
                    table.column<int>("seven", computedSql: "7");
                    table.column<int>("id", generated: true);
                    table.primaryKey(["id"]);
                });
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropTable("stamps");
                schema.dropTable("marks");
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
        foreach (['sharp_migrations', 'stamps', 'marks'] as $table) {
            Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
        }
        ob_start();
        Sharp\Internal\drive(new Sharp\Data\Migrations($database, new Sharp\Testing\FakeConsole(), [new App\Migrations\M20261227000000_Create()])->migrate(new Sharp\Data\MigrateOptions()));
        Sharp\Internal\drive(new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole())->run());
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
alone 1
3 saved
several 2 3
marked 1 7
