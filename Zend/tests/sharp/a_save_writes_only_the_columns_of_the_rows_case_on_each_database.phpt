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
    'app/Data/CacheStatus.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Tag;

        [Tag("status")]
        public sealed interface CacheStatus {}
        SHARP,
    'app/Data/CacheStatusBlocked.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Key;

        [Key("blocked")]
        public struct CacheStatusBlocked : CacheStatus
        {
            public CacheStatusBlocked(
                [Column("reasons")]
                public string reasons { get; },
                [Column("dependencies")]
                public string dependencies { get; },
            ) {}
        }
        SHARP,
    'app/Data/CacheStatusCacheable.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Key;

        [Key("cacheable")]
        public struct CacheStatusCacheable : CacheStatus
        {
            public CacheStatusCacheable(
                [Column("dependencies")]
                public string dependencies { get; },
            ) {}
        }
        SHARP,
    'app/Data/CachePolicy.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.Index;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("cache_policies")]
        [Index("name", isUnique: true)]
        public class CachePolicy
        {
            public string name { get; set; } = "";

            [Column("status")]
            public late CacheStatus status { get; set; }

            [Key]
            public late int id { get; private set; }

            public static CachePolicy of(string name, CacheStatus status)
            {
                const policy = new CachePolicy();
                policy.name = name;
                policy.status = status;

                return policy;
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

            public DbSet<CachePolicy> policies => this.set<CachePolicy>();
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.IO.Console;

        public class Queries
        {
            public Queries(private Database database, private Console console) {}

            public async void run()
            {
                const data = new Shop(this.database);
                data.policies.add(CachePolicy.of("added", new CacheStatusCacheable("a")));
                data.policies.add(CachePolicy.of("moved", new CacheStatusBlocked("[\"stale\"]", "m")));
                data.policies.add(CachePolicy.of("flipped", new CacheStatusBlocked("[\"old\"]", "f")));
                this.console.writeLine(`${await data.saveChanges()} added`);

                const read = new Shop(this.database);
                const added = await Queries.named(read, "added");
                this.console.writeLine(`${await read.saveChanges()} written of an unchanged row`);
                added.status = new CacheStatusCacheable("b");
                this.console.writeLine(`${await read.saveChanges()} written of a changed row`);

                await this.upsert(CachePolicy.of("added", new CacheStatusCacheable("c")));
                await this.upsert(CachePolicy.of("upserted", new CacheStatusCacheable("u")));
            }

            public async void change()
            {
                const data = new Shop(this.database);
                const moved = await Queries.named(data, "moved");
                moved.status = new CacheStatusCacheable("m");
                await data.saveChanges();
                await this.upsert(CachePolicy.of("flipped", new CacheStatusCacheable("f")));
            }

            private static async CachePolicy named(Shop data, string name) =>
                await data.policies.filter(row => row.name == name).first();

            private async void upsert(CachePolicy policy)
            {
                await new Shop(this.database).policies.executeUpsert(
                    [policy],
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
        [$id, $reasons] = $types[$driver];
        Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS cache_policies'));
        Sharp\Internal\drive($database->execute("CREATE TABLE cache_policies (id $id, name VARCHAR(20) NOT NULL UNIQUE, status VARCHAR(20) NOT NULL, reasons $reasons, dependencies VARCHAR(20) NOT NULL)"));
        $queries = new App\Data\Queries($database, new Sharp\IO\SystemConsole());
        $show = function () use ($database): void {
            foreach (Sharp\Internal\drive($database->query('SELECT name, status, reasons, dependencies FROM cache_policies ORDER BY name')) as $row) {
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
            if ($changed !== "added cacheable [] c\nflipped cacheable [] f\nmoved cacheable [] m\nupserted cacheable [] u\n") {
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
added cacheable [] c
flipped blocked ["old"] f
moved blocked ["stale"] m
upserted cacheable [] u
