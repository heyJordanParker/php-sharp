--TEST--
Migrations.migrate applies each pending migration once, in list order, each in a transaction with the row of sharp_migrations that records it, stops at a migration that throws with its id unrecorded, and refuses a list that holds one id twice before it makes any table, on SQLite, and on PostgreSQL and MySQL when SHARP_TEST_POSTGRES and SHARP_TEST_MYSQL name them
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('database-migrations', [
    'app/Migrations/CreateOrders.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class CreateOrders : Migration
        {
            public override string id => "2026_12_11_create_orders";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("CREATE TABLE orders (id INTEGER PRIMARY KEY)");
            }
        }
        SHARP,
    'app/Migrations/AddTotal.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class AddTotal : Migration
        {
            public override string id => "2026_12_11_add_total";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("ALTER TABLE orders ADD COLUMN total INTEGER");
            }
        }
        SHARP,
    'app/Migrations/Breaks.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import RuntimeException;
        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class Breaks : Migration
        {
            public override string id => "2026_12_11_break";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("CREATE TABLE broken (id INTEGER)");

                throw new RuntimeException("no way");
            }
        }
        SHARP,
    'app/Migrations/CreateOrdersAgain.sharp' => <<<'SHARP'
        namespace App.Migrations;

        import Sharp.Data.MigrationBuilder;
        import Sharp.Data.Migration;

        public class CreateOrdersAgain : Migration
        {
            public override string id => "2026_12_11_create_orders";

            public override void down(MigrationBuilder schema)
            {
            }

            public override void up(MigrationBuilder schema)
            {
                schema.sql("CREATE TABLE orders_again (id INTEGER PRIMARY KEY)");
            }
        }
        SHARP,
]);

// The databases the cases run on: SQLite always, and PostgreSQL and MySQL when the environment names them as
// "connection|user|password", as `SystemPostgresDatabase` and `SystemMySqlDatabase` take them.
$providers = ['sqlite' => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $providers['postgres'] = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $providers['mysql'] = new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}

function tables(Sharp\Data\Database $database): array
{
    $sql = match (true) {
        $database instanceof Sharp\Data\SystemSqliteDatabase => "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
        $database instanceof Sharp\Data\SystemPostgresDatabase => "SELECT table_name AS name FROM information_schema.tables WHERE table_schema = 'public' ORDER BY 1",
        default => 'SELECT table_name AS name FROM information_schema.tables WHERE table_schema = DATABASE() ORDER BY 1',
    };

    return array_map(fn (array $row): string => $row['name'] ?? $row['NAME'] ?? $row['TABLE_NAME'], Sharp\Internal\drive($database->query($sql)));
}

function clear(Sharp\Data\Database $database): void
{
    foreach (['sharp_migrations', 'orders', 'orders_again', 'broken'] as $table) {
        Sharp\Internal\drive($database->execute("DROP TABLE IF EXISTS $table"));
    }
}

// The lines one provider's cases print, and whether the table a migration made before it threw is still there.
function cases(Sharp\Data\Database $database): array
{
    clear($database);
    $lines = [];
    $run = function (string $case, array $list) use ($database, &$lines): void {
        $console = new Sharp\Testing\FakeConsole();
        $code = Sharp\Internal\drive((new Sharp\Data\Migrations($database, $console, $list))->migrate(new Sharp\Data\MigrateOptions()))->code;
        $lines[] = "$case: exit $code, stdout " . json_encode($console->written) . ', stderr ' . json_encode($console->writtenErrors);
    };
    $create = new App\Migrations\CreateOrders();
    $add = new App\Migrations\AddTotal();

    $run('two migrations', [$create, $add]);
    $run('again', [$create, $add]);
    $run('a third that throws', [$create, $add, new App\Migrations\Breaks()]);
    $lines[] = 'recorded: ' . implode(', ', array_column(Sharp\Internal\drive($database->query('SELECT id FROM sharp_migrations ORDER BY id')), 'id'));
    $brokenStays = in_array('broken', tables($database), true);
    clear($database);
    $present = tables($database);
    $run('one id twice', [$create, new App\Migrations\CreateOrdersAgain()]);
    $lines[] = 'tables made: ' . implode(', ', array_diff(tables($database), $present));
    clear($database);

    return [$lines, $brokenStays];
}

$results = array_map(fn (Sharp\Data\Database $database) => migrations_locked($database, fn () => cases($database)), $providers);
echo implode("\n", $results['sqlite'][0]), "\n";
$agree = array_unique(array_map(fn (array $result): string => implode("\n", $result[0]), $results));
echo count($agree) === 1 ? "every provider agrees\n" : "the providers differ:\n" . implode("\n--\n", $agree) . "\n";
echo 'SQLite leaves the table a throwing migration made: ', $results['sqlite'][1] ? 'yes' : 'no', "\n";
remove_project($root);
?>
--EXPECT--
two migrations: exit 0, stdout ["Applied 2026_12_11_create_orders.\n","Applied 2026_12_11_add_total.\n"], stderr []
again: exit 0, stdout [], stderr []
a third that throws: exit 1, stdout [], stderr ["no way\n"]
recorded: 2026_12_11_add_total, 2026_12_11_create_orders
one id twice: exit 1, stdout [], stderr ["Two migrations have the id 2026_12_11_create_orders.\n"]
tables made: 
every provider agrees
SQLite leaves the table a throwing migration made: no
