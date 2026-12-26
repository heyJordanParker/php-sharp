--TEST--
executeUpsert adds a row whose key is new and changes one whose key is there, leaves a row a query filter hides, counts both, refuses a row that breaks another unique index, and 20 processes that each count 50 visits of one page at once leave 1,000, on each database
--EXTENSIONS--
pdo_sqlite
pcntl
--CONFLICTS--
database
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('execute-upsert', [
    'app/Data/Tenant.sharp' => <<<'SHARP'
        namespace App.Data;

        public class Tenant
        {
            public int id { get; set; } = 1;
        }
        SHARP,
    'app/Data/VisitFilter.sharp' => <<<'SHARP'
        namespace App.Data;

        public enum VisitFilter
        {
            case Tenant;
        }
        SHARP,
    'app/Data/DailyVisits.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Column;
        import Sharp.Data.Index;
        import Sharp.Data.Key;
        import Sharp.Data.Table;

        [Table("daily_visits")]
        [Index("page", isUnique: true, additionalProperties: ["day"])]
        public class DailyVisits
        {
            public DailyVisits(
                public int page { get; set; },
                public int day { get; set; },
                public int visits { get; set; },
                [Column("tenant_id")]
                public int tenantId { get; set; } = 1,
            ) {}

            [Key]
            public late int id { get; private set; }
        }
        SHARP,
    'app/Data/Setting.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.PrimaryKey;
        import Sharp.Data.Table;

        [Table("settings")]
        [PrimaryKey("area", "name")]
        public class Setting
        {
            public Setting(
                public string area { get; set; },
                public string name { get; set; },
                public string value { get; set; },
            ) {}
        }
        SHARP,
    'app/Data/Account.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Index;
        import Sharp.Data.Key;
        import Sharp.Data.MaxLength;
        import Sharp.Data.Table;

        [Table("accounts")]
        [Index("mail", isUnique: true)]
        [Index("code", isUnique: true)]
        public class Account
        {
            public Account(
                [MaxLength(100)]
                public string mail { get; set; },
                [MaxLength(100)]
                public string code { get; set; },
            ) {}

            [Key]
            public late int id { get; private set; }
        }
        SHARP,
    'app/Data/VisitData.sharp' => <<<'SHARP'
        namespace App.Data;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;
        import Sharp.Data.ModelBuilder;

        public class VisitData : DbContext
        {
            public VisitData(
                Database database,
                private Tenant tenant,
            ) : super(database) {}

            public DbSet<DailyVisits> dailyVisits => this.set<DailyVisits>();

            public DbSet<Setting> settings => this.set<Setting>();

            public DbSet<Account> accounts => this.set<Account>();

            protected override void onModelCreating(ModelBuilder model)
            {
                model.entity<DailyVisits>().hasQueryFilter(
                    VisitFilter.Tenant,
                    row => row.tenantId == this.tenant.id,
                );
            }
        }
        SHARP,
    'app/Data/Queries.sharp' => <<<'SHARP'
        namespace App.Data;

        public class Queries
        {
            public Queries(private VisitData data) {}

            public async int visit(int page, int day, int visits = 1) =>
                await this.data.dailyVisits.executeUpsert(
                    [new DailyVisits(page: page, day: day, visits: visits)],
                    key => key
                        .match(old => old.page, added => added.page)
                        .match(old => old.day, added => added.day),
                    upsert => upsert.whenMatched(change => change.set(
                        row => row.visits,
                        (old, added) => old.visits + added.visits,
                    )),
                );

            public async int fourRows() =>
                await this.data.dailyVisits.executeUpsert(
                    [
                        new DailyVisits(page: 1, day: 1, visits: 1),
                        new DailyVisits(page: 2, day: 1, visits: 1),
                        new DailyVisits(page: 3, day: 1, visits: 1),
                        new DailyVisits(page: 4, day: 1, visits: 1),
                    ],
                    key => key
                        .match(old => old.page, added => added.page)
                        .match(old => old.day, added => added.day),
                    upsert => upsert.whenMatched(change => change.set(
                        row => row.visits,
                        (old, added) => old.visits + added.visits,
                    )),
                );

            public async int many(int rows, int from = 1000)
            {
                List<DailyVisits> pages = [];
                for (int page = 1; page <= rows; page++) {
                    pages.add(new DailyVisits(page: from + page, day: 1, visits: 1));
                }

                return await this.data.dailyVisits.executeUpsert(
                    pages,
                    key => key
                        .match(old => old.page, added => added.page)
                        .match(old => old.day, added => added.day),
                );
            }

            public async int visits(int page) =>
                (await this.data.dailyVisits.ignoreQueryFilters([VisitFilter.Tenant])
                    .filter(row => row.page == page)
                    .first()).visits;

            public async int filtered() =>
                await this.data.dailyVisits.filter(row => row.page == 1).executeUpsert([]);

            public async int both() =>
                await this.data.settings.executeUpsert(
                    [new Setting("app", "both", "no")],
                    buildUpsert: upsert => upsert.whenMatched(change => change
                        .set(row => row.value, (old, added) => added.value)
                        .doNothing()),
                );

            public async int save(string value) =>
                await this.data.settings.executeUpsert([new Setting("app", "theme", value)]);

            public async int once(string value) =>
                await this.data.settings.executeUpsert(
                    [new Setting("app", "once", value)],
                    buildUpsert: upsert => upsert.whenMatched(change => change.doNothing()),
                );

            // Page 1 keeps its visits, and page 4 is another tenant's.
            public async int keep() =>
                await this.data.dailyVisits.executeUpsert(
                    [new DailyVisits(page: 1, day: 1, visits: 1), new DailyVisits(page: 4, day: 1, visits: 1)],
                    key => key
                        .match(old => old.page, added => added.page)
                        .match(old => old.day, added => added.day),
                    upsert => upsert.whenMatched(change => change.set(row => row.visits, (old, added) => old.visits)),
                );

            // Writes the column the query filter reads: page 2 leaves the tenant, page 3 stays, page 4 is hidden.
            public async int move() =>
                await this.data.dailyVisits.executeUpsert(
                    [
                        new DailyVisits(page: 2, day: 1, visits: 1, tenantId: 2),
                        new DailyVisits(page: 3, day: 1, visits: 1),
                        new DailyVisits(page: 4, day: 1, visits: 1),
                        new DailyVisits(page: 20000, day: 1, visits: 1),
                    ],
                    key => key
                        .match(old => old.page, added => added.page)
                        .match(old => old.day, added => added.day),
                    upsert => upsert.whenMatched(change => change.set(
                        row => row.tenantId,
                        (old, added) => added.tenantId,
                    )),
                );

            public async string setting(string name) =>
                (await this.data.settings.filter(row => row.name == name).first()).value;

            public async int account(string mail, string code) =>
                await this.data.accounts.executeUpsert(
                    [new Account(mail, code)],
                    key => key.match(old => old.mail, added => added.mail),
                );

            public async string accounts() =>
                (await this.data.accounts.sortedBy(row => row.id).toList())
                    .map(row => `${row.mail}:${row.code}`)
                    .join(" ");
        }
        SHARP,
]);

use Sharp\Testing\BlockOn;

$path = sys_get_temp_dir() . '/sharp-execute-upsert-' . getmypid() . '.sqlite';
$connections = query_connections();
$connections['sqlite'] = fn () => new Sharp\Data\SystemSqliteDatabase($path);
foreach ($connections as $driver => $connect) {
    $database = $connect();
    $id = match ($driver) {
        'sqlite' => 'integer primary key autoincrement',
        'pgsql' => 'serial primary key',
        'mysql' => 'int auto_increment primary key',
    };
    foreach ([
        'DROP TABLE IF EXISTS daily_visits',
        'DROP TABLE IF EXISTS settings',
        'DROP TABLE IF EXISTS accounts',
        "CREATE TABLE daily_visits (id $id, page int not null, day int not null, visits int not null, tenant_id int not null, UNIQUE (page, day))",
        'CREATE TABLE settings (area varchar(100) not null, name varchar(100) not null, value varchar(100) not null, primary key (area, name))',
        "CREATE TABLE accounts (id $id, mail varchar(100) not null unique, code varchar(100) not null unique)",
    ] as $statement) {
        Sharp\Internal\drive($database->execute($statement));
    }
    $queries = new App\Data\Queries(new App\Data\VisitData($database, new App\Data\Tenant()));

    // Page 2 and 3 are there, page 4 is another tenant's.
    Sharp\Internal\drive($database->execute('INSERT INTO daily_visits (page, day, visits, tenant_id) VALUES (2, 1, 5, 1), (3, 1, 5, 1), (4, 1, 5, 2)'));
    echo "$driver: four ", BlockOn::run($queries->fourRows()), ', visits ';
    echo implode(' ', array_map(fn ($page) => BlockOn::run($queries->visits($page)), [1, 2, 3, 4])), "\n";
    echo "$driver: one ", BlockOn::run($queries->visit(1, 1)), BlockOn::run($queries->visit(9, 1)), BlockOn::run($queries->visit(4, 1)), ', hidden ', BlockOn::run($queries->visits(4)), "\n";
    echo "$driver: many ", BlockOn::run($queries->many(1000));
    // Rows one statement wrote carry one transaction and command number.
    if ($driver === 'pgsql') {
        echo ', statements ', Sharp\Internal\drive($database->scalar('SELECT count(DISTINCT xmin::text || cmin::text) FROM daily_visits WHERE page > 1000'));
    }
    // 36,000 values are more than SQLite takes in one statement.
    echo ', again ', BlockOn::run($queries->many(1)), ', more ', BlockOn::run($queries->many(9000, 5000)), "\n";
    foreach (['filtered', 'both'] as $refused) {
        try {
            BlockOn::run($queries->$refused());
            echo "$driver: $refused ran\n";
        } catch (Sharp\InvalidOperationException $e) {
            echo "$driver: ", $e->getMessage(), "\n";
        }
    }
    echo "$driver: save ", BlockOn::run($queries->save('light')), BlockOn::run($queries->save('dark')), ' ', BlockOn::run($queries->setting('theme'));
    echo ', once ', BlockOn::run($queries->once('first')), BlockOn::run($queries->once('second')), ' ', BlockOn::run($queries->setting('once'));
    echo ', same ', BlockOn::run($queries->save('dark')), ' ', BlockOn::run($queries->keep()), ', moved ', BlockOn::run($queries->move()), "\n";
    BlockOn::run($queries->account('a@x', 'one'));
    BlockOn::run($queries->account('b@x', 'two'));
    BlockOn::run($queries->account('a@x', 'three'));
    try {
        BlockOn::run($queries->account('c@x', 'two'));
        echo "$driver: a taken code was written\n";
    } catch (Throwable $refused) {
        echo "$driver: refused a taken code, ";
    }
    echo BlockOn::run($queries->accounts()), "\n";
    unset($queries, $database);

    $children = [];
    foreach (range(1, 20) as $child) {
        $pid = pcntl_fork();
        if ($pid === 0) {
            $queries = new App\Data\Queries(new App\Data\VisitData($connect(), new App\Data\Tenant()));
            foreach (range(1, 50) as $visit) {
                BlockOn::run($queries->visit(500, 1));
            }
            exit(0);
        }
        $children[] = $pid;
    }
    foreach ($children as $pid) {
        pcntl_waitpid($pid, $status);
    }
    $queries = new App\Data\Queries(new App\Data\VisitData($connect(), new App\Data\Tenant()));
    echo "$driver: at once ", BlockOn::run($queries->visits(500)), "\n";
    unset($queries);
}
@unlink($path);
remove_project($root);
?>
--EXPECTREGEX--
sqlite: four 3, visits 1 6 6 5
sqlite: one 110, hidden 5
sqlite: many 1000, again 1, more 9000
sqlite: DbSet.executeUpsert: it writes no query but the whole set.
sqlite: DbSet.executeUpsert: one whenMatched sets columns or does nothing.
sqlite: save 11 dark, once 10 first, same 1 1, moved 3
sqlite: refused a taken code, a@x:three b@x:two
sqlite: at once 1000(
(pgsql|mysql): four 3, visits 1 6 6 5
(pgsql|mysql): one 110, hidden 5
(pgsql|mysql): many 1000(, statements 1)?, again 1, more 9000
(pgsql|mysql): DbSet.executeUpsert: it writes no query but the whole set.
(pgsql|mysql): DbSet.executeUpsert: one whenMatched sets columns or does nothing.
(pgsql|mysql): save 11 dark, once 10 first, same 1 1, moved 3
(pgsql|mysql): refused a taken code, a@x:three b@x:two
(pgsql|mysql): at once 1000)*
