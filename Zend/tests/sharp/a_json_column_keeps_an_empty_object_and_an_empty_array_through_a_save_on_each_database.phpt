--TEST--
A [ToJson] column that holds an empty JSON object or an empty array holds the same JSON after its row is read and saved, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('empty-json', [
    'app/Data/Bag.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Encoding.JsonValue;

        public struct Bag
        {
            public JsonValue a { get; }

            public Bag(JsonValue a)
            {
                this.a = a;
            }
        }
        SHARP,
    'app/Data/Doc.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Key;
        import Sharp.Data.Table;
        import Sharp.Data.ToJson;
        import Sharp.Encoding.JsonValue;

        [Table("docs")]
        public class Doc
        {
            public Doc(
                public string name { get; set; },
                [ToJson]
                public JsonValue value { get; set; },
                [ToJson]
                public Bag bag { get; set; },
            ) {}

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

            public DbSet<Doc> docs => this.set<Doc>();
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
                for (const doc of await data.docs.toList()) {
                    data.docs.add(new Doc("copy of " + doc.name, doc.value, doc.bag));
                    doc.name = "kept " + doc.name;
                }
                this.console.writeLine(`${await data.saveChanges()} saved`);
            }
        }
        SHARP,
    'app/Migrations/M20261227000000_Create.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.Migration;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.TableBuilder;
        import Sharp.Encoding.JsonValue;

        public class M20261227000000_Create : Migration
        {
            public override string id => "M20261227000000_Create";

            public override void up(MigrationBuilder schema)
            {
                schema.createTable("docs", (TableBuilder table) => {
                    table.column<string>("name");
                    table.column<JsonValue>("value");
                    table.column<JsonValue>("bag");
                    table.column<int>("id", generated: true);
                    table.primaryKey(["id"]);
                });
            }

            public override void down(MigrationBuilder schema)
            {
                schema.dropTable("docs");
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
        foreach (['sharp_migrations', 'docs'] as $table) {
            Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
        }
        ob_start();
        Sharp\Internal\drive(new Sharp\Data\Migrations($database, new Sharp\Testing\FakeConsole(), [new App\Migrations\M20261227000000_Create()])->migrate(new Sharp\Data\MigrateOptions()));
        foreach ([['1', '{}', '{"a":{}}'], ['2', '[]', '{"a":[]}'], ['3', '{"a":{}}', '{"a":{}}'], ['4', '{"a":[]}', '{"a":[]}']] as $row) {
            Sharp\Internal\drive($database->execute('INSERT INTO docs (name, value, bag) VALUES (?, ?, ?)', $row));
        }
        Sharp\Internal\drive(new App\Data\Queries($database, new Sharp\CommandLine\SystemConsole())->run());
        foreach (Sharp\Internal\drive($database->query('SELECT name, value, bag FROM docs ORDER BY id')) as $row) {
            echo $row['name'], ' ', str_replace(' ', '', $row['value']), ' ', str_replace(' ', '', $row['bag']), "\n";
        }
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
8 saved
kept 1 {} {"a":{}}
kept 2 [] {"a":[]}
kept 3 {"a":{}} {"a":{}}
kept 4 {"a":[]} {"a":[]}
copy of 1 {} {"a":{}}
copy of 2 [] {"a":[]}
copy of 3 {"a":{}} {"a":{}}
copy of 4 {"a":[]} {"a":[]}
