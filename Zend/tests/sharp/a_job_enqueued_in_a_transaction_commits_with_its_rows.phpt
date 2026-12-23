--TEST--
A Database.transaction body may enqueue a job, which commits and rolls back with the body's rows on SQLite, PostgreSQL and MySQL, once when a conflict runs the body again, and may send no request
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

// The refusal SQLite, PostgreSQL and MySQL each give a writer that another transaction's write blocks.
$conflicts = <<<'PHP'
    <?php

    namespace App;

    final class Conflict extends \PDOException
    {
        public ?array $errorInfo = ['HY000', 5, 'database is locked'];
        protected $code = '40001';
    }

    final class Conflicts
    {
        public static bool $next = false;

        // Throws once, when armed.
        public static function once(): void
        {
            if (self::$next) {
                self::$next = false;
                throw new Conflict('could not serialize access');
            }
        }
    }
    PHP;

$root = container_project('jobs-in-a-transaction', [
    'app/Conflicts.php' => $conflicts,
    'app/Shop/Placed.sharp' => <<<'SHARP'
        namespace App.Shop;

        public event Placed(string sku);
        SHARP,
    'app/Shop/Orders.sharp' => <<<'SHARP'
        namespace App.Shop;

        import App.Conflicts;
        import Sharp.Data.Database;
        import Sharp.Jobs.Jobs;

        extern Conflicts.once uses none;

        public class Orders
        {
            public Orders(private Database database, private Jobs jobs) { }

            public async int place(string sku, bool fails) =>
                await this.database.transaction(() => this.save(sku, fails));

            private async int save(string sku, bool fails)
            {
                const changed = await this.database.execute("INSERT INTO orders (sku) VALUES (?)", [sku]);
                await this.jobs.enqueue(new Placed(sku));
                Conflicts.once();
                if (fails) {
                    throw new IOException(`no courier for ${sku}`);
                }

                return changed;
            }
        }
        SHARP,
]);
require "$root/app/Conflicts.php";

$databases = ['sqlite' => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $databases['postgres'] = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $databases['mysql'] = new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}

$runs = [];
foreach ($databases as $provider => $database) {
    install_tables($database, jobs: true, locks: false);
    Sharp\Internal\drive($database->execute('CREATE TABLE orders (sku VARCHAR(20))'));
    $jobs = new Sharp\Jobs\Jobs($database, new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    $orders = new App\Shop\Orders($database, $jobs);
    $lines = [];
    foreach (['returns' => [false, false], 'throws' => [true, false], 'conflicts once' => [false, true]] as $case => [$fails, $conflict]) {
        App\Conflicts::$next = $conflict;
        try {
            Sharp\Internal\drive($orders->place('tea', $fails));
            $outcome = 'committed';
        } catch (Sharp\IOException $e) {
            $outcome = $e->getMessage();
        }
        $rows = Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM orders'));
        $stored = Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_jobs'));
        $lines[] = "a body that $case: $outcome; rows $rows, jobs $stored";
    }
    $runs[$provider] = implode("\n", $lines);
}
echo implode("\n", array_unique($runs)), "\n";
echo 'databases agree: ', count(array_unique($runs)) === 1 ? 'yes' : 'no', "\n";
remove_project($root);

try {
    remove_project(compile_project('a-request-in-a-transaction', CONTAINER_APP + install_library('vendor') + [
        'app/Shop/Sends.sharp' => <<<'SHARP'
            namespace App.Shop;

            import Sharp.Data.Database;
            import Sharp.Net.Http;

            public class Sends
            {
                public Sends(private Database database, private Http http) { }

                public async int send() => await this.database.transaction(() => this.request());

                private async int request() => (await this.http.get("https://example.com")).status;
            }
            SHARP,
    ]));
    echo "a request: built\n";
} catch (RuntimeException $e) {
    remove_project(sys_get_temp_dir() . '/sharp-test-a-request-in-a-transaction-' . getmypid());
    echo implode("\n", preg_grep('/Sends\.sharp/', explode("\n", $e->getMessage()))), "\n";
}
?>
--EXPECTF--
a body that returns: committed; rows 1, jobs 1
a body that throws: no courier for tea; rows 1, jobs 1
a body that conflicts once: committed; rows 2, jobs 2
databases agree: yes
%sSends.sharp:%s`Http`%sFunction<Async<int>() uses Database, Events, Clock>%s
