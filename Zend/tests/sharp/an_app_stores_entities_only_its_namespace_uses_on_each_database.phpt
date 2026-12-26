--TEST--
saveChanges, executeUpsert, executeUpdate and toList store and read an internal entity, its private key and the internal classes it holds, and the compile reports none of its columns as unused, on each database
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/query_project.inc';

$root = container_project('internal-entities', [
    'app/Stamp.sharp' => <<<'SHARP'
        namespace App;

        internal class Stamp
        {
            public Stamp(public string by { get; }) {}
        }
        SHARP,
    'app/Visit.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Data.Index;
        import Sharp.Data.Key;
        import Sharp.Data.Table;
        import Sharp.Data.ToJson;

        [Table("visits")]
        [Index("page", isUnique: true)]
        internal class Visit
        {
            public Visit(
                public string page { get; set; },
                public int count { get; set; },
                [ToJson]
                public Stamp stamp { get; set; },
            ) {}

            [Key]
            private late int id { get; set; }
        }
        SHARP,
    'app/ShopData.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Data.Database;
        import Sharp.Data.DbContext;
        import Sharp.Data.DbSet;

        internal class ShopData : DbContext
        {
            public ShopData(Database database) : super(database) {}

            public DbSet<Visit> visits => this.set<Visit>();
        }
        SHARP,
    'app/Counter.sharp' => <<<'SHARP'
        namespace App;

        import Sharp.Data.Database;

        public class Counter
        {
            public Counter(private Database database) {}

            public async string visit(string home, string cart)
            {
                const data = new ShopData(this.database);
                data.visits.add(new Visit(page: "home", count: 1, stamp: new Stamp(by: "ada")));
                await data.saveChanges();
                const added = await data.visits.executeUpsert(
                    [
                        new Visit(page: "home", count: 2, stamp: new Stamp(by: "bo")),
                        new Visit(page: "cart", count: 5, stamp: new Stamp(by: "cy")),
                    ],
                    key => key.match(old => old.page, added => added.page),
                    upsert => upsert.whenMatched(change => change.set(
                        row => row.count,
                        (old, added) => old.count + added.count,
                    )),
                );
                const changed = await data.visits.filter(row => row.page == cart)
                    .executeUpdate(row => row.set(visit => visit.count, visit => visit.count + 10));
                const fresh = new ShopData(this.database);
                const first = await fresh.visits.filter(row => row.page == home).first();
                first.count += 100;
                await fresh.saveChanges();
                const rows = (await new ShopData(this.database).visits.sortedBy(row => row.page).toList())
                    .map(row => `${row.page} ${row.count} ${row.stamp.by}`)
                    .join(", ");

                return `${added} ${changed}: ${rows}`;
            }
        }
        SHARP,
]);

exec(escapeshellarg(sharp_executable()) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' test --no-run 2>&1', $output);
echo count(preg_grep('/never used|never read/', $output)), " columns reported unused\n";

use Sharp\Testing\BlockOn;

$path = sys_get_temp_dir() . '/sharp-internal-entities-' . getmypid() . '.sqlite';
$connections = query_connections();
$connections['sqlite'] = fn () => new Sharp\Data\SystemSqliteDatabase($path);
foreach ($connections as $driver => $connect) {
    $database = $connect();
    $id = match ($driver) {
        'sqlite' => 'integer primary key autoincrement',
        'pgsql' => 'serial primary key',
        'mysql' => 'int auto_increment primary key',
    };
    Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS visits'));
    Sharp\Internal\drive($database->execute("CREATE TABLE visits (id $id, page varchar(100) not null unique, count int not null, stamp text not null)"));
    echo "$driver: ", BlockOn::run((new App\Counter($database))->visit('home', 'cart')), "\n";
    unset($database);
}
@unlink($path);
remove_project($root);
?>
--EXPECTREGEX--
0 columns reported unused
sqlite: 2 1: cart 15 cy, home 103 ada(
(pgsql|mysql): 2 1: cart 15 cy, home 103 ada)*
