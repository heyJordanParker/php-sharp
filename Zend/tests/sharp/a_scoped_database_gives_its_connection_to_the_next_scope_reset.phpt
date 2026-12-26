--TEST--
A scoped database gives its connection back when its scope ends: 150 scopes share one, on PostgreSQL and MySQL, none sees what an earlier scope set, and one that comes back inside a transaction is closed
--SKIPIF--
<?php
foreach (['SHARP_TEST_POSTGRES', 'SHARP_TEST_MYSQL'] as $server) {
    if (!is_string(getenv($server))) die("skip $server names no server");
}
?>
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';

$root = container_project('database-scoped-connection', [
    'app/Data/Module.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.PostgresDatabase;
        import Sharp.Data.SystemMySqlDatabase;
        import Sharp.Data.SystemPostgresDatabase;
        import Sharp.System.Environment;

        module
        {
            scoped PostgresDatabase(Environment environment) =
                new SystemPostgresDatabase(
                    environment.require("PG_HOST"),
                    environment.require("PG_USER"),
                    environment.require("PG_PASSWORD"),
                );
            scoped SystemMySqlDatabase(Environment environment) =
                new SystemMySqlDatabase(
                    environment.require("MYSQL_HOST"),
                    environment.require("MYSQL_USER"),
                    environment.require("MYSQL_PASSWORD"),
                );
            transient Visit = Visit;
        }
        SHARP,
    'app/Data/Visit.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.PostgresDatabase;
        import Sharp.Data.SystemMySqlDatabase;

        public class Visit
        {
            public Visit(private PostgresDatabase postgres, private SystemMySqlDatabase mysql) { }

            public async string postgresSession()
            {
                const found = await this.postgres.scalar("SELECT current_setting('app.tenant', true)") as string ?? "";
                const id = await this.postgres.scalar("SELECT pg_backend_pid()") as int ?? 0;
                await this.postgres.execute("SELECT set_config('app.tenant', 'first', false)");

                return `${id} ${found}`;
            }

            public async string mysqlSession()
            {
                const found = await this.mysql.scalar("SELECT @tenant") as string ?? "";
                const id = await this.mysql.scalar("SELECT CONNECTION_ID()") as int ?? 0;
                await this.mysql.execute("SET @tenant = 'first'");

                return `${id} ${found}`;
            }

            public async string mood(string type) =>
                await this.postgres.scalar(`SELECT 'calm'::${type}`) as string ?? "";

            public async void leaveOpen()
            {
                await this.postgres.execute("BEGIN");
                await this.mysql.execute("START TRANSACTION");
            }
        }
        SHARP,
]);
foreach (['postgres' => 'PG', 'mysql' => 'MYSQL'] as $driver => $prefix) {
    $named = getenv($driver === 'postgres' ? 'SHARP_TEST_POSTGRES' : 'SHARP_TEST_MYSQL');
    foreach (array_combine(['HOST', 'USER', 'PASSWORD'], test_database($named, $driver)) as $part => $value) {
        putenv("{$prefix}_$part=$value");
    }
}

$container = new Sharp\Container();
$scope = fn (Closure $work) => Sharp\Scope::run(fn () => Sharp\Internal\drive($work($container->get('App\Data\Visit'))));

foreach (['postgres', 'mysql'] as $driver) {
    $sessions = [];
    for ($i = 0; $i < 150; $i++) {
        $sessions[$scope(fn ($visit) => $visit->{"{$driver}Session"}())] = true;
    }
    echo $driver, ": ", count($sessions), " session over 150 scopes, ",
        preg_match('/^\d+ $/', array_key_first($sessions)) === 1 ? "with nothing set" : "with a value left", "\n";
}

$server = new Sharp\Data\SystemPostgresDatabase(getenv('PG_HOST'), getenv('PG_USER'), getenv('PG_PASSWORD'));
Sharp\Internal\drive($server->execute("CREATE TYPE first_mood AS ENUM ('calm')"));
Sharp\Internal\drive($server->execute("CREATE TYPE second_mood AS ENUM ('calm')"));
$server->dispose();
echo $scope(fn ($visit) => $visit->mood('first_mood')), "\n";
echo $scope(fn ($visit) => $visit->mood('second_mood')), "\n";

$before = [$scope(fn ($visit) => $visit->postgresSession()), $scope(fn ($visit) => $visit->mysqlSession())];
$scope(fn ($visit) => $visit->leaveOpen());
$after = [$scope(fn ($visit) => $visit->postgresSession()), $scope(fn ($visit) => $visit->mysqlSession())];
echo "after an open transaction: ", $before[0] === $after[0] ? "same" : "new", " postgres session, ",
    $before[1] === $after[1] ? "same" : "new", " mysql session\n";
?>
--EXPECT--
postgres: 1 session over 150 scopes, with nothing set
mysql: 1 session over 150 scopes, with nothing set
calm
calm
after an open transaction: new postgres session, new mysql session
