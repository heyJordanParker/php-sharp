--TEST--
DbConnectionInterceptor.connectionOpened runs once for each database a scope builds, before its first statement, one that a transaction runs included, and its value is gone for the next database, on PostgreSQL and MySQL
--SKIPIF--
<?php if (!getenv('SHARP_TEST_POSTGRES') && !getenv('SHARP_TEST_MYSQL')) die('skip no database server'); ?>
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';

$root = container_project('connection-opened', [
    'app/Data/Tenant.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbConnectionInterceptor;

        public class Tenant : DbConnectionInterceptor
        {
            public Tenant(private string set) {}

            public async void connectionOpened(Database database)
            {
                await database.execute(this.set);
            }
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.CommandLine.Console;

        public class Queries
        {
            public Queries(private Console console, private string read) {}

            public async void reads(Database database)
            {
                this.console.writeLine(await this.value(database));
                this.console.writeLine(await this.value(database));
            }

            public async void transacts(Database database)
            {
                this.console.writeLine(await database.transaction(() => this.value(database)));
            }

            private async string value(Database database)
            {
                const value = await database.scalar(this.read);

                return value == null ? "none" : value as string ?? "other";
            }
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$drivers = [
    'postgres' => ['SHARP_TEST_POSTGRES', Sharp\Data\SystemPostgresDatabase::class, "SELECT set_config('app.tenant', (COALESCE(NULLIF(current_setting('app.tenant', true), '')::int, 0) + 1)::text, false)", "SELECT NULLIF(current_setting('app.tenant', true), '')"],
    'mysql' => ['SHARP_TEST_MYSQL', Sharp\Data\SystemMySqlDatabase::class, 'SET @tenant = IFNULL(@tenant, 0) + 1', 'SELECT CAST(@tenant AS CHAR)'],
];
$console = new Sharp\CommandLine\SystemConsole();
$reports = [];
foreach ($drivers as $driver => [$variable, $class, $set, $read]) {
    if (!is_string($named = getenv($variable))) {
        continue;
    }
    [$connection, $user, $password] = test_database($named, $driver);
    $queries = new App\Data\Queries($console, $read);
    ob_start();
    foreach (['reads', 'transacts'] as $call) {
        $scoped = new $class($connection, $user, $password, [new App\Data\Tenant($set)]);
        BlockOn::run($queries->$call($scoped));
        $scoped->dispose();
        $next = new $class($connection, $user, $password);
        BlockOn::run($queries->reads($next));
        $next->dispose();
    }
    $reports[$driver] = ob_get_clean();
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
1
1
none
none
1
none
none
